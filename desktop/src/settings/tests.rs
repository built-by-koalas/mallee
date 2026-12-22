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
    let (_, cx) = app.add_window_view(|_, _| Shell { data: Some(data), agents: Some(Arc::new(agents)), ..Default::default() });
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
    click(cx, "pick-20 pt");
    assert!(cx.debug_bounds("pick-20 pt").is_none(), "picking closes the menu");
    assert_eq!(cx.update(|_, cx| (prose(16., cx), prose(23., cx))), (px(20.), px(29.)));
    assert_eq!(Prefs::read(), Prefs { look: Look::Dark, reading: 20 });
    click(cx, "select-Agent");
    assert!(cx.debug_bounds("pick-grok").is_none(), "an agent not installed is not offered");
    let model: &'static str = Box::leak(format!("pick-{}", agent_words("codex", "gpt-6.3")).into_boxed_str());
    click(cx, model);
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
