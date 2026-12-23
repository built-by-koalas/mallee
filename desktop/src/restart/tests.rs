use super::*;
use crate::{Catalog, Project, State, Theme, Thread, catalog::Day, tabs::Tabs};
use gpui::{TestAppContext, VisualTestContext, px, size};
use mallee::types::ConversationHead;
use std::{fs, path::Path};

/// A thread with a transcript of its own in `dir`, there or not.
fn thread(dir: &Path, id: &str) -> Thread {
    let mut head = ConversationHead { id: id.into(), asked: id.into(), cwd: dir.to_str().unwrap().into(), pane: format!("%{id}"), ..Default::default() };
    (head.conv.id, head.conv.agent, head.conv.file) = (id.into(), "codex", dir.join(format!("{id}.jsonl")));
    Thread { head, pane: None, state: State::Idle, project: Some(0), remote: None, subs: vec![], day: Day::Today, started: 0 }
}

/// One run of the app: these threads listed, the newest first, in the second project. It ends as one that is killed.
fn run(dir: &Path, listed: &[&str], go: impl FnOnce(&gpui::Entity<Shell>, &mut VisualTestContext)) {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    app.set_global(Keeps(dir.join("kept")));
    let (view, cx) = app.add_window_view(|_, cx| {
        let mut shell = Shell::default();
        shell.start_keeping(cx);
        shell
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    list(dir, listed, &view, cx);
    go(&view, cx);
}

fn list(dir: &Path, listed: &[&str], view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) {
    let project = |root: &Path, threads| Project { root: root.to_str().unwrap().into(), threads };
    let koala = Thread { head: Default::default(), project: None, ..thread(dir, "koala") };
    let threads = listed.iter().map(|id| thread(dir, id)).collect();
    let first = Thread { project: Some(0), ..thread(dir, "elsewhere") };
    let mut projects = vec![project(&dir.join("other"), vec![first]), project(dir, threads)];
    projects[1].threads.iter_mut().for_each(|t| t.project = Some(1));
    view.update(cx, |s, cx| {
        s.data = Some(Catalog { projects, koala, unread: Default::default() });
        s.show_listed(cx);
        s.prune_tabs();
    });
    cx.run_until_parked();
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mallee-restart-{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for id in ["new", "old", "elsewhere"] {
        fs::write(dir.join(format!("{id}.jsonl")), "").unwrap();
    }
    dir
}

fn at(view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |s, _| s.thread().map(|t| t.head.conv.id.clone()))
}

fn select(id: &str, dir: &Path, view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) {
    let key = thread(dir, id).key();
    view.update(cx, |s, cx| s.select(key, cx));
    cx.run_until_parked();
}

// 30. A restart opened the newest thread of the first project.
#[test]
fn a_restart_opens_the_thread_or_page_you_were_in() {
    let dir = folder("place");
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(at(view, cx).as_deref(), Some("elsewhere"), "nothing kept yet");
        select("old", &dir, view, cx);
    });
    run(&dir, &["new", "old"], |view, cx| assert_eq!(at(view, cx).as_deref(), Some("old")));
    // Its agent's history is slow to read: nothing else is shown meanwhile, and being ended then loses nothing.
    run(&dir, &["new"], |view, cx| assert_eq!(at(view, cx), None));
    run(&dir, &["new"], |view, cx| {
        list(&dir, &["new", "old"], view, cx);
        assert_eq!(at(view, cx).as_deref(), Some("old"));
    });
    // The person does not wait for it.
    run(&dir, &["new"], |view, cx| {
        select("new", &dir, view, cx);
        list(&dir, &["new", "old"], view, cx);
        assert_eq!(at(view, cx).as_deref(), Some("new"));
        select("old", &dir, view, cx);
    });
    // It never comes: the project's newest.
    run(&dir, &["new"], |view, cx| {
        cx.executor().advance_clock(WAIT);
        cx.run_until_parked();
        assert_eq!(at(view, cx).as_deref(), Some("new"));
        select("new", &dir, view, cx);
        view.update(cx, |s, cx| s.open_notes(cx));
        let notes = view.read_with(cx, |s, _| s.notes.clone().unwrap());
        notes.update(cx, |v, cx| v.open("plan", cx));
        cx.run_until_parked();
    });
    // Notes with its note open, and the thread behind it.
    run(&dir, &["old", "new"], |view, cx| {
        view.read_with(cx, |s, cx| {
            assert!(s.in_notes);
            assert_eq!(s.notes.as_ref().unwrap().read(cx).at(), (Some(dir.clone()), Some("plan".into())));
        });
        assert_eq!(at(view, cx).as_deref(), Some("new"));
        view.update(cx, |s, cx| {
            s.in_notes = false;
            s.open_new_thread(false, "", cx);
        });
        cx.run_until_parked();
    });
    run(&dir, &["old", "new"], |view, cx| {
        view.read_with(cx, |s, _| assert!(!s.in_notes && s.new_thread.is_some() && s.project == 1));
    });
    fs::remove_dir_all(&dir).unwrap();
}

// 29. Nine tabs came back as one.
#[test]
fn a_restart_brings_back_each_threads_tabs_and_the_one_in_front() {
    let dir = folder("tabs");
    let tabs = |view: &gpui::Entity<Shell>, cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.current_tabs().map_or((vec![], None), |t| (t.other.clone(), s.active_tab().cloned())));
    let (file, note) = (Tab::File(dir.join("new.jsonl")), Tab::Note("plan".into()));
    run(&dir, &["new", "old"], |view, cx| {
        for id in ["old", "new"] {
            select(id, &dir, view, cx);
            view.update(cx, |s, cx| {
                s.open_tab(file.clone(), cx);
                s.open_tab(note.clone(), cx);
            });
        }
        // Put there as if opened, for none is started here.
        view.update(cx, |s, cx| {
            let Tabs { other, active, .. } = s.tabs.get_mut(&thread(&dir, "new").key()).unwrap();
            other.splice(0..0, [Tab::Shell(1), Tab::Job("gone".into())]);
            *active = 3;
            cx.notify();
        });
        cx.run_until_parked();
        select("old", &dir, view, cx);
    });
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(tabs(view, cx), (vec![file.clone(), note.clone()], Some(note.clone())));
        cx.run_until_parked();
    });
    // A thread not opened in the run between has kept its own.
    run(&dir, &["new", "old"], |view, cx| {
        select("new", &dir, view, cx);
        assert_eq!(tabs(view, cx), (vec![file.clone(), note.clone()], Some(file.clone())), "no shell, nor a job with no run");
        // Closed, they stay closed.
        view.update(cx, |s, cx| {
            s.close_tab(cx);
            s.activate_tab(1, cx);
            s.close_tab(cx);
        });
        cx.run_until_parked();
    });
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(at(view, cx).as_deref(), Some("new"));
        assert_eq!(tabs(view, cx), (vec![], None));
    });
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_restart_opens_machines_a_projects_factory_or_the_run_you_were_in() {
    let (_home, _one) = crate::sidebar::tests::private_home();
    let dir = folder("pages");
    let root = dir.to_str().unwrap().to_owned();
    let is = |view: &gpui::Entity<Shell>, cx: &mut VisualTestContext| view.read_with(cx, |s, _| (s.machines.is_some(), matches!(s.page, Some(relay::Page::Factory(_)))));
    run(&dir, &["new", "old"], |view, cx| {
        select("old", &dir, view, cx);
        view.update(cx, |s, cx| s.open_machines(crate::machines::At::List, cx));
        cx.run_until_parked();
    });
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!((is(view, cx), at(view, cx).as_deref()), ((true, false), Some("old")));
        view.update(cx, |s, cx| s.open_factory(1, cx));
        cx.run_until_parked();
    });
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(is(view, cx), (false, true));
        // Its project is not here any more: left out, with nothing said.
        view.update(cx, |s, _| {
            (s.page, s.kept.page) = (None, Some(Page::Factory("/gone".into())));
            s.resume.on = true;
            (s.selected, s.document, s.new_thread) = (None, None, None);
        });
        list(&dir, &["new", "old"], view, cx);
        assert_eq!(is(view, cx), (false, false));
    });
    // A run is read after the first listing, and waited for.
    let mut made = crate::factory::tests::waiting();
    (made.root, made.worktree) = (root.clone(), Some(root.clone()));
    let runs = |made: &mallee::factory::Run| vec![(root.clone(), vec![made.clone()])];
    run(&dir, &["new", "old"], |view, cx| {
        view.update(cx, |s, cx| {
            s.took_runs(runs(&made), cx);
            s.select(crate::factory::key(&made), cx);
        });
        cx.run_until_parked();
    });
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(at(view, cx), None, "nothing else is shown meanwhile");
        view.update(cx, |s, cx| s.took_runs(runs(&made), cx));
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!(s.run().map(|r| r.id.clone()), Some(made.id.clone())));
    });
    // One that is gone leaves the project's newest.
    run(&dir, &["new", "old"], |view, cx| {
        view.update(cx, |s, cx| s.took_runs(vec![(root.clone(), vec![])], cx));
        cx.run_until_parked();
        assert_eq!(at(view, cx).as_deref(), Some("new"));
    });
    fs::remove_dir_all(&dir).unwrap();
}

/// The thread behind a page was read by a restart, though nobody saw it.
#[test]
fn a_restart_reads_no_thread_behind_a_page_and_keeps_a_page_that_waits_for_the_account() {
    let (_home, _one) = crate::sidebar::tests::private_home();
    let dir = folder("unread");
    let done = |view: &gpui::Entity<Shell>, cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| {
            let t = &mut s.data.as_mut().unwrap().projects[1].threads[0];
            t.state = State::Done;
            let key = t.key();
            s.data.as_mut().unwrap().unread.insert(key, vec![]);
            s.show_listed(cx);
        });
        cx.run_until_parked();
    };
    let unread = |view: &gpui::Entity<Shell>, cx: &mut VisualTestContext| view.read_with(cx, |s, _| {
        let t = &s.data.as_ref().unwrap().projects[1].threads[0];
        assert_eq!(s.selected, Some(t.key()));
        (s.unread(t, &t.key()), s.data.as_ref().unwrap().unread.contains_key(&t.key()))
    });
    run(&dir, &["new", "old"], |view, cx| {
        select("new", &dir, view, cx);
        view.update(cx, |s, cx| s.open_notes(cx));
        cx.run_until_parked();
    });
    run(&dir, &["new", "old"], |view, cx| {
        // As at the start: nothing is open yet, and the reading says it is done.
        view.update(cx, |s, _| {
            (s.in_notes, s.selected, s.document, s.resume.on) = (false, None, None, true);
            s.read.clear();
        });
        done(view, cx);
        assert!(view.read_with(cx, |s, _| s.in_notes));
        assert_eq!(unread(view, cx), (true, true));
        // Seen once Notes is left.
        view.update(cx, |s, cx| {
            s.in_notes = false;
            s.show_listed(cx);
        });
        assert_eq!(unread(view, cx), (false, false));
    });
    // The team thread open is not known before the account is: ended by then, the app has it still.
    let team = Some(Page::Team("lab/plans".into()));
    let kept = || drafts::kept::<Kept>(&dir.join("kept/desktop-place"));
    let mut place = kept();
    place.page.clone_from(&team);
    drafts::keep(&dir.join("kept/desktop-place"), &place).unwrap();
    run(&dir, &["new", "old"], |view, cx| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!((at(view, cx).as_deref(), kept().page), (Some("new"), team.clone()));
    });
    // The person goes on elsewhere: it does not come over that.
    run(&dir, &["new", "old"], |view, cx| {
        select("old", &dir, view, cx);
        assert!(view.read_with(cx, |s, _| s.resume.account.is_none()));
        assert_eq!(kept().page, None);
    });
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_app_is_refused_until_the_first_one_ends() {
    let dir = folder("one");
    let (words, other) = (dir.join("kept"), dir.join("other"));
    let first = only_one(&words, Duration::ZERO).unwrap().expect("nobody else is open");
    fs::write(words.join("desktop-place"), "mine").unwrap();
    assert!(only_one(&words, Duration::from_millis(120)).unwrap().is_none());
    assert_eq!(fs::read_to_string(words.join("desktop-place")).unwrap(), "mine");
    assert!(only_one(&other, Duration::ZERO).unwrap().is_some(), "another folder, another app");
    // A restart: the old app is still ending.
    let ending = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        first.unlock().unwrap();
    });
    assert!(only_one(&words, Duration::from_secs(20)).unwrap().is_some());
    ending.join().unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

/// A fresh process holds the lock and is killed.
#[test]
fn a_killed_app_does_not_keep_the_next_one_out() {
    const HOLD: &str = "MALLEE_TEST_HOLDS";
    if let Some(dir) = std::env::var_os(HOLD).map(PathBuf::from) {
        let _held = only_one(&dir, Duration::ZERO).unwrap().unwrap();
        fs::write(dir.join("held"), "").unwrap();
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    let dir = folder("killed");
    let mut app = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .env(HOLD, &dir)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !dir.join("held").exists() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let while_open = only_one(&dir, Duration::ZERO);
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(dir.join("held").exists() && while_open.unwrap().is_none());
    assert!(only_one(&dir, Duration::from_secs(20)).unwrap().is_some());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_could_not_be_read_is_said_once_and_kept() {
    let dir = folder("half-a-file");
    let place = dir.join("kept/desktop-place");
    fs::create_dir(dir.join("kept")).unwrap();
    fs::write(&place, "half a fi").unwrap();
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(view.read_with(cx, |s, _| s.unread_files.clone()), [dir.join("kept/desktop-place.unread-1")]);
        let close = cx.debug_bounds("unread-files-close").expect("the line that says so").center();
        cx.simulate_click(close, gpui::Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("unread-files-close").is_none());
        select("old", &dir, view, cx);
    });
    run(&dir, &["new", "old"], |view, cx| {
        assert_eq!(at(view, cx).as_deref(), Some("old"), "kept anew");
        assert!(cx.debug_bounds("unread-files-close").is_none());
    });
    assert_eq!(fs::read_to_string(dir.join("kept/desktop-place.unread-1")).unwrap(), "half a fi");
    fs::remove_dir_all(&dir).unwrap();
}
