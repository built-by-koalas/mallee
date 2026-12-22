use super::*;
use crate::{Catalog, Project, State, Thread, catalog::Day, sidebar::tests::private_home};
use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use mallee::agents::Model;
use std::sync::Arc;

fn agent(name: &str, installed: bool, models: &[&str]) -> AgentInfo {
    let models = models.iter().map(|m| Model { id: (*m).into(), label: String::new() }).collect();
    AgentInfo { name: name.into(), models, installed, ..Default::default() }
}

/// The app with Settings opened by its key, on a private config folder; the shell's window and Settings'.
fn open<'a>(app: &'a mut TestAppContext, root: &str) -> (AnyWindowHandle, Entity<Settings>, &'a mut VisualTestContext) {
    app.update(|cx| {
        cx.set_global(Theme::dark());
        cx.set_global(Prefs::read());
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(super::open);
        cx.on_action(|_: &crate::Close, cx| crate::close(cx));
    });
    let koala = Thread {
        head: Default::default(),
        pane: None,
        state: State::Idle,
        project: None,
        remote: None,
        subs: vec![],
        day: Day::Today,
        started: 0,
    };
    let project = Project { root: root.into(), other_checkouts: vec![], threads: vec![] };
    let data = Catalog { projects: vec![project], koala, waiting: false, unread: Default::default() };
    let agents = vec![agent("claude", true, &["opus"]), agent("codex", true, &["gpt-6.3"]), agent("grok", false, &["grok-9"])];
    let (_, cx) = app.add_window_view(|_, _| Shell { data: Some(data), agents: Some(Arc::new(agents)), agents_read: Some(gpui::Task::ready(())), ..Default::default() });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let shell = cx.update(|window, _| window.window_handle());
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    let window = settings_window(cx).expect("Settings opened");
    let settings = window.entity(cx).unwrap();
    let cx = Box::leak(Box::new(VisualTestContext::from_window(window.into(), cx)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (shell, settings, cx)
}

fn settings_window(cx: &mut VisualTestContext) -> Option<gpui::WindowHandle<Settings>> {
    cx.windows().iter().find_map(|w| w.downcast::<Settings>())
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

#[test]
fn theme_reading_size_and_the_default_agent_are_kept_where_the_apps_read_them() {
    let (_home, _one) = private_home();
    mallee::session::remember("claude", "opus");
    let mut app = TestAppContext::single();
    let (shell, settings, cx) = open(&mut app, "/dev/null/mallee");
    assert_eq!(cx.update(|_, cx| *cx.global::<Prefs>()), Prefs { look: Look::System, reading: 16 });
    click(cx, "look-Light");
    assert!(cx.update(|_, cx| cx.global::<Theme>().bg == Theme::light().bg));
    click(cx, "look-Dark");
    assert!(cx.update(|_, cx| cx.global::<Theme>().bg == Theme::dark().bg));
    click(cx, "select-Reading");
    click(cx, "pick-20");
    assert!(cx.debug_bounds("pick-20").is_none(), "picking closes the menu");
    assert_eq!(cx.update(|_, cx| (prose(16., cx), prose(23., cx))), (px(20.), px(29.)));
    assert_eq!(Prefs::read(), Prefs { look: Look::Dark, reading: 20 });
    click(cx, "select-Agent");
    assert!(cx.debug_bounds("pick-grok ").is_none(), "an agent not installed is not offered");
    click(cx, "pick-codex gpt-6.3");
    assert_eq!(mallee::session::last_chosen(), Some(("codex".into(), "gpt-6.3".into())));
    settings.read_with(cx, |s, _| assert_eq!((s.menu, s.failed.clone()), (None, None)));
    click(cx, "notifications");
    assert!(!notify::on());
    click(cx, "notifications");
    assert!(notify::on());
    // Opened again it is the same window, and closing it leaves the app's.
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 2);
    cx.simulate_keystrokes("secondary-w");
    cx.run_until_parked();
    assert_eq!(cx.windows(), [shell]);
}

#[test]
fn a_change_leaves_the_rest_of_the_file_and_one_not_kept_is_not_shown() {
    let (_home, _one) = private_home();
    let mut app = TestAppContext::single();
    let (_, settings, cx) = open(&mut app, "/dev/null/mallee");
    let file = mallee::config_file("desktop");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    // Changed elsewhere since the app started.
    std::fs::write(&file, "theme\tlight\n").unwrap();
    click(cx, "select-Reading");
    click(cx, "pick-18");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "theme\tlight\nreading\t18\n");
    assert_eq!(cx.update(|_, cx| *cx.global::<Prefs>()), Prefs { look: Look::Light, reading: 18 });
    // Not text: left as it is, and said.
    std::fs::write(&file, b"theme\tlight\nname\t\xff\n").unwrap();
    click(cx, "look-Dark");
    assert_eq!(std::fs::read(&file).unwrap(), b"theme\tlight\nname\t\xff\n");
    assert_eq!(cx.update(|_, cx| cx.global::<Prefs>().look), Look::Light);
    settings.read_with(cx, |s, _| assert!(s.failed.is_some()));
    // The default agent's too.
    let last = mallee::config_file("last");
    let _ = std::fs::remove_file(&last);
    std::fs::create_dir_all(last.join("in-the-way")).unwrap();
    settings.update(cx, |s, cx| s.done(Ok(()), cx));
    click(cx, "select-Agent");
    click(cx, "pick-codex gpt-6.3");
    settings.read_with(cx, |s, _| assert!(s.failed.is_some()));
    std::fs::remove_dir_all(&last).unwrap();
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn memory_is_the_project_on_screen_and_agents_are_looked_for_again() {
    let (home, _one) = private_home();
    let repo = |name: &str| {
        let dir = home.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(std::process::Command::new("git").current_dir(&dir).args(["init", "-q"]).status().unwrap().success());
        dir.canonicalize().unwrap().to_str().unwrap().to_owned()
    };
    let (shop, notes) = (repo("memory-shop"), repo("memory-notes"));
    let mut app = TestAppContext::single();
    let (_, settings, cx) = open(&mut app, &shop);
    let shell = settings.read_with(cx, |s, _| s.shell.clone());
    let files = |cx: &mut VisualTestContext| {
        settings.read_with(cx, |s, _| s.memory[1..].iter().map(|m| (m.title.clone(), m.file.clone())).collect::<Vec<_>>())
    };
    let of = |name: &str, root: &str| vec![(format!("In {name}"), Path::new(root).join(".git/mallee-memory.json"))];
    assert_eq!(files(cx), of("memory-shop", &shop));
    shell.update(cx, |s, cx| {
        let project = Project { root: notes.clone(), other_checkouts: vec![], threads: vec![] };
        s.data.as_mut().unwrap().projects.push(project);
        s.project = 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(files(cx), of("memory-notes", &notes));
    // Back at Settings, what was installed or taken off since shows.
    shell.update(cx, |s, cx| {
        s.agents = Some(Arc::new(vec![agent("claude", true, &["a/opus", "b/opus"]), agent("gone", true, &[])]));
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "select-Agent");
    for id in ["pick-claude a/opus", "pick-claude b/opus"] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
    click(cx, "select-Agent");
    shell.update(cx, |s, _| s.agents_read = None);
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    shell.read_with(cx, |s, _| {
        let names: Vec<_> = s.agents.as_ref().unwrap().iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["claude", "codex", "pi", "opencode", "agy", "grok"]);
        assert!(s.agents_read.is_none(), "and can be again");
    });
    shell.update(cx, |s, cx| {
        s.agents = Some(Arc::new(vec![agent("grok", false, &[])]));
        cx.notify();
    });
    click(cx, "select-Agent");
    assert!(cx.debug_bounds("no-agents").is_some());
}

#[test]
fn memory_adds_a_fact_and_forgets_one_only_once_asked() {
    let (home, _one) = private_home();
    let file = home.join("memory-test.json");
    let _ = std::fs::remove_file(&file);
    memory::add(&file, "Tests run on fedora", "").unwrap();
    let mut app = TestAppContext::single();
    let (_, settings, cx) = open(&mut app, "/dev/null/mallee");
    // Never the person's own: that file is under HOME.
    settings.update(cx, |s, cx| {
        s.memory.truncate(1);
        s.memory[0].file = file.clone();
        s.read(cx);
    });
    click(cx, "Memory");
    click(cx, "field-Add a fact for every project");
    cx.simulate_input("Release from main");
    cx.simulate_keystrokes("enter");
    let facts = || memory::read(&file).into_iter().map(|f| f.fact).collect::<Vec<_>>();
    assert_eq!(facts(), ["Tests run on fedora", "Release from main"]);
    settings.read_with(cx, |s, cx| assert_eq!(s.memory[0].field.read(cx).text(), ""));
    click(cx, "ask-forget-0-1");
    assert_eq!(facts().len(), 2, "asked first");
    click(cx, "keep-0-1");
    click(cx, "ask-forget-0-1");
    click(cx, "forget-0-1");
    assert_eq!(facts(), ["Release from main"]);
}

#[test]
fn an_account_says_whether_it_is_signed_in_only_where_its_agent_lets_it_be_seen() {
    let account = |logged_in| Account {
        agent: "claude".into(),
        name: "default".into(),
        home: String::new(),
        default: true,
        logged_in,
        shared: vec![],
    };
    assert_eq!(signed(&account(LoggedIn::Yes)), Some("Signed in"));
    assert_eq!(signed(&account(LoggedIn::No)), Some("Not signed in"));
    assert_eq!(signed(&account(LoggedIn::Unknown)), None);
}
