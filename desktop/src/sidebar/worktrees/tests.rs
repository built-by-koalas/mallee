use super::*;
use crate::{
    Catalog,
    catalog::{Checkout, Day, State, ThreadKey},
    sidebar::Marks,
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use mallee::types::ConversationHead;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command, sync::Arc, time::Duration};

/// `live` ones have a pane. `cwd` is on `machine`, or here.
fn thread(name: &str, agent: &str, state: State, cwd: &str, machine: Option<&str>, live: bool, subs: Vec<Thread>) -> Thread {
    Thread {
        head: ConversationHead {
            id: name.into(),
            pane: format!("%{name}"),
            asked: name.into(),
            agent: agent.into(),
            cwd: cwd.into(),
            ..Default::default()
        },
        pane: live.then(|| Arc::new(mallee::mux::Pane { id: format!("%{name}"), ..Default::default() })),
        state,
        project: Some(0),
        remote: machine.map(|m| Checkout { machine: m.into(), branch: "relay-live-api".into() }),
        subs,
        day: Day::Today,
        started: 0,
    }
}

fn entry(name: &str, machine: &str, agents: usize) -> Entry {
    Entry {
        key: Key { machine: machine.into(), path: format!("/{name}") },
        name: name.into(),
        branch: format!("{name}-branch"),
        main: name == "main",
        running: agents,
        waiting: 0,
        unreachable: false,
        agents: vec![("codex".into(), State::Working); agents],
    }
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// On a button: it is pressed as the key comes up.
fn enter(cx: &mut VisualTestContext) {
    press(cx, "enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("missing {name}")).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn shows(cx: &mut VisualTestContext, name: &'static str) -> bool {
    cx.debug_bounds(name).is_some()
}

fn until(cx: &mut VisualTestContext, what: &str, ready: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("waited for {what}");
}

#[test]
fn a_few_quiet_worktrees_are_listed_all_when_typed_and_the_pick_stays_as_machines_answer() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (picker, cx) = app.add_window_view(|_, cx| Picker::new("/app".into(), None, cx));
    cx.update(|window, cx| {
        window.activate_window();
        let focus = picker.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    let mut all = vec![entry("arusha", "", 2), entry("moshi", "fedora", 1), entry("main", "", 0)];
    all.extend((0..63).map(|i| entry(&format!("quiet-{i:02}"), "", 0)));
    let set = |cx: &mut VisualTestContext, all: &[Entry]| picker.update(cx, |p, cx| p.set(all.to_vec(), 3, cx));
    let picked = |cx: &mut VisualTestContext| picker.read_with(cx, |p, _| (p.lines().len(), p.tree(p.lines().get(p.at)).map(|e| e.name.clone())));
    set(cx, &all);
    // All worktrees, two with agents, two without, 62 more, New worktree…
    assert_eq!(picker.read_with(cx, |p, _| p.lines()), [
        Line::All, Line::Tree(0), Line::Tree(1), Line::Tree(2), Line::Tree(3), Line::More(62), Line::New,
    ]);
    // The first worktree is picked, until another is by hand: then that one stays, wherever it moves to.
    assert_eq!(picked(cx).1.as_deref(), Some("arusha"));
    press(cx, "down");
    assert_eq!(picked(cx).1.as_deref(), Some("moshi"));
    all.insert(0, entry("zanzibar", "box", 1));
    set(cx, &all);
    assert_eq!(picked(cx).1.as_deref(), Some("moshi"));
    // Three without agents need no "more".
    set(cx, &all[..6]);
    assert!(!picker.read_with(cx, |p, _| p.lines()).iter().any(|l| matches!(l, Line::More(_))));
    // Typing finds any of them by name, branch or machine, and picks the first.
    set(cx, &all);
    cx.simulate_input("quiet-5");
    assert_eq!(picked(cx), (11, Some("quiet-50".into())));
    press(cx, "backspace backspace backspace backspace backspace backspace backspace");
    cx.simulate_input("fedora");
    assert_eq!(picked(cx), (2, Some("moshi".into())));
    // The one shown is never behind "more".
    picker.update(cx, |p, cx| {
        (p.typed, p.moved) = (Input::default(), false);
        p.current = Some(all[40].key.clone());
        p.set(all.clone(), 3, cx);
    });
    assert_eq!(picked(cx), (69, Some(all[40].name.clone())));
}

#[test]
fn a_click_or_a_menu_is_for_the_worktree_that_was_drawn_and_nothing_acts_out_of_sight() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (picker, cx) = app.add_window_view(|_, cx| Picker::new("/app".into(), None, cx));
    let said = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    cx.update(|window, cx| {
        window.activate_window();
        let focus = picker.read(cx).focus.clone();
        window.focus(&focus, cx);
        let said = said.clone();
        cx.subscribe(&picker, move |_, event, _| {
            if let Said::Pick(Some(key)) | Said::Open(key) = event {
                said.borrow_mut().push(key.path.clone());
            }
        })
        .detach();
    });
    let few = vec![entry("arusha", "", 1), entry("moshi", "", 1)];
    let more = vec![entry("aba", "box", 1), entry("arusha", "", 1), entry("moshi", "", 1)];
    let set = |cx: &mut VisualTestContext, all: &[Entry]| {
        picker.update(cx, |p, cx| p.set(all.to_vec(), 3, cx));
        cx.run_until_parked();
    };
    let heard = || std::mem::take(&mut *said.borrow_mut());
    let button = |button, down, position| -> gpui::PlatformInput {
        match down {
            true => gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { button, position, click_count: 1, ..Default::default() }),
            false => gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { button, position, click_count: 1, ..Default::default() }),
        }
    };
    // A machine answers, and the window has not drawn it yet when the click comes: also with fewer rows than before.
    for (before, after) in [(&few, &more), (&more, &few)] {
        set(cx, before);
        let at = cx.debug_bounds("worktree-moshi").unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.update(|window, cx| {
            picker.update(cx, |p, cx| p.set(after.clone(), 3, cx));
            for down in [true, false] {
                window.dispatch_event(button(MouseButton::Left, down, at), cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(heard(), ["/moshi"]);
        set(cx, before);
        cx.update(|window, cx| {
            picker.update(cx, |p, cx| p.set(after.clone(), 3, cx));
            window.dispatch_event(button(MouseButton::Right, true, at), cx);
        });
        cx.run_until_parked();
        assert_eq!(picker.read_with(cx, |p, _| p.menu.as_ref().map(|m| m.name.clone())).as_deref(), Some("moshi"));
        press(cx, "escape");
    }
    // Pressed on one row and let go on another that took its place: neither.
    set(cx, &few);
    let at = cx.debug_bounds("worktree-arusha").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    set(cx, &more);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    assert!(heard().is_empty());

    // What is typed over a menu does not search behind it, and the menu goes with its row.
    let menu = |cx: &mut VisualTestContext| picker.read_with(cx, |p, _| (p.menu.as_ref().map(|m| m.name.clone()), p.typed.buf.text.clone()));
    picker.update(cx, |p, cx| p.open_menu(&few[1].key, cx));
    cx.run_until_parked();
    cx.simulate_input("xb");
    assert_eq!(menu(cx), (Some("moshi".into()), String::new()));
    set(cx, &few);
    assert_eq!(menu(cx).0.as_deref(), Some("moshi"));
    assert!(shows(cx, "worktree-menu"));
    set(cx, &few[..1]);
    assert_eq!(menu(cx).0, None);
    press(cx, "d");
    assert!(picker.read_with(cx, |p, _| p.deleting.is_none()));
    assert!(heard().is_empty());
}

#[test]
fn new_threads_picker_has_no_all_and_finds_one_of_seventy() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let all: Vec<_> = (0..70).map(|i| entry(&format!("w-{i:02}"), "", usize::from(i < 2))).collect();
    let (picker, cx) = app.add_window_view(|_, cx| Picker::places("/dev/null/app".into(), Some(all[60].key.clone()), cx));
    picker.update(cx, |p, cx| p.set(all.clone(), 0, cx));
    picker.update(cx, |p, _| {
        let lines = p.lines();
        assert_eq!((lines[0], lines.len(), lines[70]), (Line::Tree(0), 71, Line::New));
        assert_eq!(p.at, 60, "the one it is in, not behind \"more\"");
        p.current = None;
        p.all = false;
        assert_eq!(p.lines(), [Line::Tree(0), Line::Tree(1), Line::Tree(2), Line::Tree(3), Line::More(66), Line::New]);
        p.typed.replace(None, "w-69-branch");
        assert_eq!(p.lines(), [Line::Tree(69), Line::New]);
    });
}

#[test]
fn a_waiting_agent_is_among_those_a_row_shows() {
    let mut e = entry("arusha", "", 4);
    e.agents.push(("agy".into(), State::Waiting));
    let working = ("codex".to_owned(), State::Working);
    assert_eq!(first(&e), [&("agy".to_owned(), State::Waiting), &working, &working]);
}

/// The catalog names a thread's checkout by its real folder; here a link is not looked up, on the window's thread.
#[test]
fn placing_a_thread_reads_no_disk() {
    let temp = std::env::temp_dir().join(format!("mallee-place-{}", std::process::id()));
    fs::create_dir_all(temp.join("app")).unwrap();
    let temp = fs::canonicalize(temp).unwrap();
    let at = |name: &str| temp.join(name).to_str().unwrap().to_owned();
    std::os::unix::fs::symlink(at("app"), at("link")).unwrap();
    let tree = |path: String| mallee::places::Worktree { path, ..Default::default() };
    let here = |trees| Machine { worktrees: trees, ..Default::default() };
    let away = Machine { name: "box".into(), ..here(vec![tree("/app".into())]) };
    let places = [here(vec![tree(at("app")), tree(at("app/trees/fix")), tree(at("app/.claude/worktrees/own"))]), away];
    let koala = thread("koala", "claude", State::Idle, "/", None, true, vec![]);
    let found = |folder: &str| agents(&koala, &[thread("Saves", "codex", State::Idle, &at(folder), None, true, vec![])], 0, &places).remove(0).at.unwrap().path;
    let got = [found("link"), found("app/src"), found("app/trees/fix/src"), found("app.gone"), found("app/.claude/worktrees/own")];
    fs::remove_dir_all(&temp).unwrap();
    assert_eq!(got, [at("link"), at("app"), at("app/trees/fix"), at("app.gone"), at("app")]);
    assert_eq!(place("box", "/app/src", &places), Key { machine: "box".into(), path: "/app".into() });
}

/// Reaches only the "machines" kept as folders in `$FAKE`; mini never answers.
const SSH: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in -o) shift 2;; -*) shift; [ "$1" = -- ] || continue;; *) target=$1; shift; break;; esac; done
[ "$1" = -- ] && shift
host=${target#*@}
[ "$1" = -O ] && exit 1
[ -d "$FAKE/$host" ] && [ ! -f "$FAKE/away" ] || { echo "ssh: connect to host $host port 22: Operation timed out" >&2; exit 255; }
HOME=$FAKE/$host; export HOME; cd; exec sh -c "$*"
"#;

const MALLEE: &str = r#"#!/bin/sh
[ "$1 $2" = "worktrees --json" ] || exit 2
printf '[{"name":"mallee","branch":"main","main":true,"path":"/h/mallee"},{"name":"moshi","branch":"relay-live-api","path":"/h/mallee.moshi"}]'
"#;

/// Runs again in a process of its own, with a private home and tmux and the fake ssh first on its PATH.
#[test]
fn a_picked_worktree_narrows_the_list_and_is_renamed_and_deleted_from_its_row() {
    if std::env::var_os("FAKE").is_none() {
        let top = std::env::temp_dir().join(format!("mallee-pick-{}", std::process::id()));
        let (home, fake, bin) = (top.join("home"), top.join("fake"), top.join("bin"));
        let here = home.join("src/mallee");
        for dir in [&here, &bin, &home.join("config/mallee"), &fake.join("box/.local/bin")] {
            fs::create_dir_all(dir).unwrap();
        }
        let git = |dir: &Path, args: &[&str]| {
            let ran = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output();
            assert!(ran.unwrap().status.success(), "git {args:?}");
        };
        git(&here, &["init", "-qb", "main"]);
        git(&here, &["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&here, &["remote", "add", "origin", "/nowhere"]);
        git(&top, &["clone", "-q", here.to_str().unwrap(), fake.join("box/src/mallee").to_str().unwrap()]);
        fs::write(home.join("config/mallee/places.toml"), "names = [\"arusha\", \"dodoma\", \"kilwa\"]\n").unwrap();
        for (path, text) in [(bin.join("ssh"), SSH), (fake.join("box/.local/bin/mallee"), MALLEE)] {
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ran = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env("FAKE", &fake)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("TMUX_TMPDIR", &top)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env_remove("MALLEE_MUX_TMUX_SOCKET")
            .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()))
            .output()
            .unwrap();
        assert!(ran.status.success(), "{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        return fs::remove_dir_all(top).unwrap();
    }
    // As git names it: a Mac's temp folder is behind a link.
    let root = fs::canonicalize(format!("{}/src/mallee", std::env::var("HOME").unwrap())).unwrap().to_str().unwrap().to_owned();
    let new = |branch: &str| alone::run(&["new".into(), root.clone(), branch.into()]).unwrap();
    let (arusha, dodoma, kilwa) = (new("factory-core"), new("plan-fixes"), new("tui-tabs"));
    assert!(arusha.ends_with(".arusha") && dodoma.ends_with(".dodoma") && kilwa.ends_with(".kilwa"));
    // Not looked for: the picker shows no changes.
    fs::write(format!("{kilwa}/note"), "x").unwrap();
    mallee::remote::machine::save("box", "dev@box", None).unwrap();
    mallee::remote::machine::save("mini", "mini", None).unwrap();

    use State::{Done, Waiting, Working};
    let types = thread("factory-types", "codex", Working, &root, None, true, vec![]);
    let core = thread("Build the core", "claude", Working, &format!("{arusha}/src"), None, true, vec![types]);
    let gate = thread("factory-gate", "agy", Waiting, &arusha, None, true, vec![]);
    let threads = vec![
        core,
        thread("Saves", "codex", Working, &root, None, true, vec![gate]),
        thread("Relay API", "claude", Done, "/h/mallee.moshi/src", Some("box"), true, vec![]),
        Thread { day: Day::Earlier, ..thread("Old tabs", "codex", Done, &kilwa, None, false, vec![]) },
    ];
    let helper = thread("factory-notes", "codex", Working, &arusha, None, true, vec![]);
    let elsewhere = Thread { project: None, ..thread("elsewhere", "codex", Working, "/tmp", None, true, vec![]) };
    let koala = Thread { project: None, ..thread("koala", "claude", State::Idle, "/", None, true, vec![helper, elsewhere]) };
    let catalog = Catalog {
        projects: vec![Project { root: root.clone(), threads }, Project { root: "/dev/null/wazo".into(), threads: vec![] }],
        koala,
        unread: Default::default(),
    };
    let mut app = TestAppContext::single();
    app.executor().allow_parking();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, _| Shell {
        data: Some(catalog),
        marks: Marks::default(),
        // The agents of the machine this runs on are not asked for.
        agents_read: Some(gpui::Task::ready(())),
        ..Default::default()
    });
    cx.update(|window, cx| {
        cx.bind_keys(crate::bindings(false));
        window.activate_window();
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();

    // Every machine's worktrees, with those that have agents first.
    click(cx, "worktrees");
    until(cx, "box and mini", |cx| view.read_with(cx, |s, _| s.worktrees.projects[&root].machines.len() == 3) && shows(cx, "worktree-moshi"));
    let at = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let p = s.worktrees.picker.as_ref().unwrap().1.read(cx);
            (p.live, p.entries.iter().map(|e| (e.name.clone(), e.agents.len())).collect::<Vec<_>>())
        })
    };
    let (live, listed) = at(cx);
    // Koala's sub in this project counts, its other one does not; nor does a thread that ended.
    assert_eq!(live, 6);
    let listed: Vec<_> = listed.iter().map(|(n, a)| (n.as_str(), *a)).collect();
    assert_eq!(listed, [("arusha", 4), ("mallee", 3), ("moshi", 1), ("mallee", 0), ("dodoma", 0), ("kilwa", 0)]);

    assert!(view.read_with(cx, |s, _| s.worktrees.projects[&root].machines.iter().flat_map(|m| &m.worktrees).all(|w| !w.dirty)));

    // Tab goes along its rows, and what is typed after is still the picker's. ⌘W and the Inbox take it away.
    let picker = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| s.worktrees.picker.as_ref().map(|(_, p)| (p.read(cx).at, p.read(cx).typed.buf.text.clone())))
    };
    press(cx, "tab tab shift-tab");
    assert_eq!(picker(cx), Some((2, String::new())));
    cx.simulate_input("aru");
    assert_eq!(picker(cx).unwrap().1, "aru");
    press(cx, "ctrl-w");
    assert_eq!(picker(cx), None);
    click(cx, "worktrees");
    view.update_in(cx, |s, window, cx| s.toggle_inbox(window, cx));
    cx.run_until_parked();
    assert!(picker(cx).is_none() && view.read_with(cx, |s, _| s.inbox.is_some()));
    press(cx, "escape");
    assert!(view.read_with(cx, |s, _| s.inbox.is_none()));
    click(cx, "list-options");
    press(cx, "up up");
    press(cx, "enter");
    assert!(view.read_with(cx, |s, _| s.list_options.is_none()) && picker(cx).is_some(), "Show one worktree… by keys");
    until(cx, "arusha again", |cx| shows(cx, "worktree-arusha"));

    // Enter picks arusha: its threads with their subs, and subs that run there under a parent that does not.
    press(cx, "enter");
    assert!(!shows(cx, "worktree-picker") && shows(cx, "worktree-chip"));
    let rows = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, _| {
            let mut rows: Vec<_> = s.in_worktree(s.project().unwrap()).iter().map(|l| (l.thread.title().to_owned(), l.parent.map(str::to_owned))).collect();
            rows.sort();
            rows
        })
    };
    let row = |name: &str, parent: Option<&str>| (name.to_owned(), parent.map(str::to_owned));
    assert_eq!(rows(cx), [row("Build the core", None), row("factory-gate", Some("Saves")), row("factory-notes", Some("koala"))]);
    for shown in ["Build the core", "factory-types", "factory-gate", "New thread in arusha", "2 in other worktrees"] {
        assert!(shows(cx, shown), "{shown}");
    }
    for gone in ["Saves", "Relay API", "Old tabs", "label-Today", "New thread"] {
        assert!(!shows(cx, gone), "{gone}");
    }
    // Koala's sub is on both lists, each row its own: Tab goes through all of them.
    let stops = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.blur(cx));
        let mut seen = vec![];
        loop {
            cx.update(|window, cx| window.focus_next(cx));
            let now = cx.update(|window, cx| window.focused(cx));
            if seen.contains(&now) {
                return seen.len();
            }
            seen.push(now);
        }
    };
    let fold = |cx: &mut VisualTestContext, fold: bool| {
        view.update(cx, |s, cx| {
            let koala = s.data.as_ref().unwrap().koala.key();
            if fold { s.folded.insert(koala) } else { s.folded.remove(&koala) };
            cx.notify();
        });
        cx.run_until_parked();
    };
    let open = stops(cx);
    fold(cx, true);
    assert_eq!(open - stops(cx), 2, "factory-notes and elsewhere");
    fold(cx, false);
    // New thread starts there. Escape right after a pick shows every worktree again, and stops no agent.
    click(cx, "New thread in arusha");
    assert_eq!(view.read_with(cx, |s, cx| s.new_thread.as_ref().unwrap().read(cx).cwd.clone()), arusha);
    click(cx, "Show all worktrees");
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%Saves".into()), cx));
    cx.run_until_parked();
    let composing = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).document.as_ref().unwrap().read(cx).compose.focus.is_focused(window))
    };
    click(cx, "worktrees");
    press(cx, "escape");
    assert!(composing(cx), "dismissed, the composer has the keys again");
    // A thread that opens by itself behind the list asks for the keyboard: the list keeps it.
    click(cx, "worktrees");
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%Relay API".into()), cx));
    let ask = |cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| s.document.as_ref().unwrap().update(cx, |v, cx| {
            v.compose.focus_on_open = true;
            cx.notify();
        }));
        cx.run_until_parked();
    };
    ask(cx);
    cx.simulate_input("dodo");
    assert!(!composing(cx) && picker(cx).unwrap().1 == "dodo");
    press(cx, "escape");
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%Saves".into()), cx));
    cx.run_until_parked();
    click(cx, "worktrees");
    cx.simulate_input("arusha");
    press(cx, "enter");
    assert!(shows(cx, "worktree-chip") && !composing(cx));
    press(cx, "escape");
    assert!(!shows(cx, "worktree-chip") && shows(cx, "Relay API"));
    // The question that waits in arusha is in the Inbox whatever the list shows.
    let asks = |cx: &mut VisualTestContext| {
        let items = view.read_with(cx, |s, _| s.inbox_items().iter().filter_map(|i| Some(i.pane.as_ref()?.id.clone())).collect::<Vec<_>>());
        (items, shows(cx, "state-inbox"))
    };
    let all = asks(cx);
    assert!(all.0.contains(&"%factory-gate".to_owned()) && all.1);

    // One on another machine: its thread, and no new one from here.
    let find = |cx: &mut VisualTestContext, typed: &str| {
        click(cx, "worktrees");
        cx.simulate_input(typed);
        cx.run_until_parked();
    };
    find(cx, "relay-live");
    press(cx, "enter");
    assert_eq!(rows(cx), [row("Relay API", None)]);
    assert_eq!(asks(cx), all);
    assert!(shows(cx, "worktree-chip-machine"));
    // The repository there is gone: so is the filter, which is said. It comes back.
    let there = format!("{}/box/.local/bin/mallee", std::env::var("FAKE").unwrap());
    fs::write(&there, "#!/bin/sh\necho '[]'\n").unwrap();
    click(cx, "worktrees");
    until(cx, "the filter gone", |cx| !shows(cx, "worktree-chip"));
    assert!(shows(cx, "worktree-gone"));
    fs::write(&there, MALLEE).unwrap();
    press(cx, "escape");
    find(cx, "relay-live");
    until(cx, "moshi again", |cx| shows(cx, "worktree-moshi"));
    press(cx, "enter");
    assert_eq!(rows(cx), [row("Relay API", None)]);
    assert!(shows(cx, "5 in other worktrees") && !shows(cx, "New thread in moshi") && !shows(cx, "New thread"));
    assert!(shows(cx, "no-new-thread"));
    // Each project has its own filter; the other's list is whole.
    click(cx, "wazo");
    assert!(!shows(cx, "worktree-chip"));
    click(cx, "mallee");
    assert!(shows(cx, "worktree-chip"));
    // A machine that goes away keeps its worktrees, and the filter.
    fs::write(format!("{}/away", std::env::var("FAKE").unwrap()), "").unwrap();
    click(cx, "5 in other worktrees");
    let moshi = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.worktree_entries().into_iter().find(|e| e.name == "moshi"));
    until(cx, "box to be away", |cx| moshi(cx).is_some_and(|e| e.unreachable));
    // A project started while the worktree is only seen there is still that one.
    assert!(shows(cx, "worktree-chip"));
    // It opens, and does nothing else from here.
    click(cx, "worktree-moshi");
    click(cx, "worktrees");
    press(cx, "right r");
    assert!(shows(cx, "worktree-menu") && view.read_with(cx, |s, cx| s.worktrees.picker.as_ref().unwrap().1.read(cx).renaming.is_none()));
    press(cx, "escape escape");
    click(cx, "Show all worktrees");
    assert!(!shows(cx, "worktree-chip") && !shows(cx, "worktree-gone"));
    // In the smallest window the list is as wide as there is room.
    let wide = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(size(px(640.), px(400.)));
    click(cx, "worktrees");
    let at = cx.debug_bounds("worktree-picker").unwrap();
    assert!(at.right() <= px(640.) && at.size.width > px(300.), "{at:?}");
    press(cx, "escape");
    cx.simulate_resize(wide);
    cx.run_until_parked();

    // Older threads are not left behind a folded Earlier; an empty worktree says so.
    find(cx, "kilwa");
    press(cx, "enter");
    assert!(shows(cx, "Old tabs"));
    find(cx, "plan-fixes");
    press(cx, "enter");
    assert!(rows(cx).is_empty() && shows(cx, "New thread in dodoma"));

    // Renamed from its row: the chip follows, and New thread's list; the folder and branch stay.
    click(cx, "New thread in dodoma");
    // Machines, open behind it, has the new name too.
    view.update(cx, |s, cx| s.open_machines(At::List, cx));
    find(cx, "dodoma");
    press(cx, "right r");
    press(cx, "backspace backspace backspace backspace backspace backspace");
    cx.simulate_input("plans");
    press(cx, "enter");
    until(cx, "the new name", |cx| shows(cx, "New thread in plans"));
    until(cx, "it in New thread", |cx| {
        view.read_with(cx, |s, cx| s.new_thread.as_ref().unwrap().read(cx).trees.iter().any(|w| w.label.as_deref() == Some("plans")))
    });
    until(cx, "it on Machines", |cx| view.read_with(cx, |s, _| s.machines_here().iter().any(|w| w == "plans")));
    view.update(cx, |s, _| s.machines = None);
    assert!(Path::new(&dodoma).exists());
    press(cx, "escape");

    // Deleting is refused over work not committed, then does it, and the filter goes with the worktree.
    fs::write(format!("{dodoma}/note"), "x").unwrap();
    find(cx, "plans");
    press(cx, "right d");
    until(cx, "why it stays", |cx| shows(cx, "worktree-stays"));
    assert!(!shows(cx, "Delete"));
    // Tab has only Cancel to go to.
    press(cx, "tab tab");
    enter(cx);
    assert!(!shows(cx, "worktree-stays") && shows(cx, "worktree-plans"));
    fs::remove_file(format!("{dodoma}/note")).unwrap();
    press(cx, "right d");
    until(cx, "Delete", |cx| shows(cx, "Delete"));
    assert!(Path::new(&dodoma).exists());
    press(cx, "tab tab shift-tab");
    assert!(shows(cx, "Delete") && Path::new(&dodoma).exists());
    press(cx, "tab");
    enter(cx);
    until(cx, "the worktree gone", |cx| !shows(cx, "worktree-chip"));
    assert!(!Path::new(&dodoma).exists());
    assert_eq!(view.read_with(cx, |s, _| s.worktree_entries().iter().filter(|e| e.name == "plans").count()), 0);
    // The main one is not offered it.
    press(cx, "backspace backspace backspace backspace backspace");
    let main = view.read_with(cx, |s, _| s.worktree_entries().into_iter().find(|e| e.main && e.key.machine.is_empty()).unwrap());
    assert!(!Picker::can(&main, Do::Delete) && Picker::can(&main, Do::Rename) && Picker::can(&main, Do::Stack));
    press(cx, "escape");

    // ⌘K, here over the picker, finds one by its branch. Open goes on to its first thread.
    click(cx, "worktrees");
    view.update_in(cx, |s, window, cx| s.toggle_palette(window, cx));
    cx.run_until_parked();
    cx.simulate_input("factory-core");
    press(cx, "enter");
    assert!(shows(cx, "worktree-chip") && shows(cx, "New thread in arusha"));
    press(cx, "escape");
    assert!(!shows(cx, "worktree-chip"));
    find(cx, "kilwa");
    press(cx, "right enter");
    assert_eq!(view.read_with(cx, |s, _| s.selected.clone()), Some(ThreadKey::Pane("%Old tabs".into())));
    // Without groups by project the list narrows the same.
    view.update(cx, |s, cx| {
        s.marks.options.by_project = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(shows(cx, "worktree-chip") && shows(cx, "Old tabs") && !shows(cx, "Saves"));

    // New worktree… is made in the picker's project, whichever the open thread is of.
    let root = view.update(cx, |s, _| {
        let data = s.data.as_mut().unwrap();
        let root = data.projects[0].root.clone();
        data.projects.push(crate::catalog::Project { root: "/dev/null/elsewhere".into(), threads: vec![] });
        data.koala.subs.push(Thread { project: Some(1), ..thread("away", "codex", State::Idle, "/dev/null/elsewhere", None, false, vec![]) });
        s.selected = Some(ThreadKey::Pane("%away".into()));
        assert_eq!((s.project, s.checkout_project()), (0, 1));
        root
    });
    for said in [Said::New, Said::Stack(root.clone())] {
        view.update_in(cx, |s, window, cx| {
            let picker = cx.new(|cx| Picker::new(root.clone(), None, cx));
            s.worktree_said(&picker, &said, window, cx);
        });
        assert_eq!(view.read_with(cx, |s, _| s.machines_root()), Some(root.clone()));
        view.update(cx, |s, _| s.machines = None);
    }
    view.update(cx, |s, _| {
        let data = s.data.as_mut().unwrap();
        data.koala.subs.pop();
        data.projects.pop();
        s.selected = Some(ThreadKey::Pane("%Old tabs".into()));
    });

    // Machines, Designs and Notes give way to each other, and to what is said on the thread's place.
    let places = |cx: &mut VisualTestContext, go: fn(&mut Shell, &mut Context<Shell>)| {
        view.update(cx, go);
        cx.run_until_parked();
        view.read_with(cx, |s, _| (s.machines.is_some(), s.in_designs, s.in_notes))
    };
    assert_eq!(places(cx, |s, cx| s.open_machines(At::List, cx)), (true, false, false));
    assert_eq!(places(cx, |s, cx| s.open_designs(cx)), (false, true, false));
    assert_eq!(places(cx, |s, cx| s.open_machines(At::List, cx)), (true, false, false));
    assert_eq!(places(cx, |s, cx| s.open_notes(cx)), (false, false, true));
    assert_eq!(places(cx, |s, cx| s.open_machines(At::List, cx)), (true, false, false));
    assert_eq!(places(cx, |s, cx| s.say("The folder is gone".into(), cx)), (false, false, false));

    // A machine removed takes the filter on its worktree with it.
    fs::remove_file(format!("{}/away", std::env::var("FAKE").unwrap())).unwrap();
    find(cx, "relay-live");
    until(cx, "moshi there", |cx| shows(cx, "worktree-moshi"));
    press(cx, "enter");
    assert_eq!(rows(cx), [row("Relay API", None)]);
    assert!(places(cx, |s, cx| s.open_machines(At::List, cx)).0);
    until(cx, "box on the page", |cx| shows(cx, "Remove box…"));
    click(cx, "Remove box…");
    click(cx, "Remove box");
    until(cx, "the filter gone with box", |cx| !shows(cx, "worktree-chip"));
    // The person took it away: nothing to say. A folder deleted from outside is said at the next reading.
    assert!(!shows(cx, "worktree-gone"));
    find(cx, "kilwa");
    press(cx, "enter");
    let kilwa = view.read_with(cx, |s, _| s.worktree_filter().unwrap().path.clone());
    view.update(cx, |s, cx| s.check_filter(cx));
    cx.run_until_parked();
    assert!(shows(cx, "worktree-chip"));
    fs::remove_dir_all(&kilwa).unwrap();
    view.update(cx, |s, cx| s.check_filter(cx));
    until(cx, "that it is gone", |cx| shows(cx, "worktree-gone"));
    assert!(!shows(cx, "worktree-chip") && view.read_with(cx, |s, _| s.worktree_filter().is_none()));
    click(cx, "Show all worktrees");
    assert!(!shows(cx, "worktree-gone"));
}

#[test]
fn a_folder_named_after_its_branch_says_it_once_and_a_delete_refused_names_no_tmux_ids() {
    assert_eq!(called("shop.fix-login", "fix/login"), ("fix/login", ""));
    assert_eq!(called("tax", "tax"), ("tax", ""));
    assert_eq!(called("shop.dodoma", "fix/login"), ("shop.dodoma", "fix/login"));
    assert_eq!(called("shop", ""), ("shop", ""));

    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (picker, cx) = app.add_window_view(|_, cx| Picker::new("/app".into(), None, cx));
    let mut long = entry("shop.cart-totals-rounding", "", 1);
    long.branch = "cart/totals-rounding".into();
    picker.update(cx, |p, cx| p.set(vec![long, entry("dodoma", "", 1)], 2, cx));
    cx.run_until_parked();
    let width = |cx: &mut VisualTestContext, name| cx.debug_bounds(name).unwrap().size.width;
    assert_eq!(width(cx, "worktree-name-dodoma"), px(NAME));
    assert!(width(cx, "worktree-name-shop.cart-totals-rounding") > px(NAME + 60.));

    let running = ["claude %0 in mallee-shop-9e82ee", "claude %3 in mallee-shop-9e82ee", "job web (tax)", "zsh %1 in mallee-shop-9e82ee"];
    let p = Preview { running: running.map(str::to_owned).to_vec(), ..Default::default() };
    assert_eq!(refused(&p).unwrap(), "It stays: Still running · 2 claude, job web (tax), zsh");
}

#[test]
fn what_is_typed_keeps_its_pick_as_the_list_is_sorted_again() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (picker, cx) = app.add_window_view(|_, cx| Picker::places("/app".into(), None, cx));
    cx.update(|window, _| window.activate_window());
    let set = |cx: &mut VisualTestContext, names: &[&str]| {
        picker.update(cx, |p, cx| p.set(names.iter().map(|n| entry(n, "", 1)).collect(), 3, cx));
        cx.run_until_parked();
        picker.read_with(cx, |p, _| p.tree(p.lines().get(p.at)).map(|e| e.name.clone()))
    };
    set(cx, &["arusha", "tax-old"]);
    cx.simulate_input("tax");
    assert_eq!(set(cx, &["tax-new", "arusha", "tax-old"]).as_deref(), Some("tax-old"));
    // The one it is in, once that is read, and the first again when the picked one is gone.
    picker.update(cx, |p, _| p.current = Some(entry("tax-here", "", 1).key));
    assert_eq!(set(cx, &["tax-new", "tax-old", "tax-here"]).as_deref(), Some("tax-here"));
    assert_eq!(set(cx, &["tax-new", "tax-old"]).as_deref(), Some("tax-new"));
}

#[test]
fn a_machine_that_cannot_say_its_worktrees_keeps_them_and_the_filter() {
    let tree = mallee::places::Worktree { name: "moshi".into(), path: "/moshi".into(), machine: "box".into(), ..Default::default() };
    let said = |answers, detail: &str, worktrees| Machine { name: "box".into(), answers, detail: detail.into(), worktrees, ..Default::default() };
    let mut at = Places::default();
    at.hear(said(Some(true), "", vec![tree]));
    for (answers, why) in [(Some(false), "timed out"), (Some(true), "mallee is not installed there"), (Some(true), "its mallee said nothing mallee reads")] {
        at.hear(said(answers, why, vec![]));
        assert_eq!(at.entries().len(), 1, "{why}");
    }
    at.hear(said(Some(false), "timed out", vec![]));
    assert!(at.entries()[0].unreachable);
    let mut all = Worktrees { projects: HashMap::from([("/app".to_owned(), at)]), picker: None };
    all.came_back(&["box".to_owned()]);
    let at = all.projects.get_mut("/app").unwrap();
    assert!(!at.entries()[0].unreachable);
    at.hear(said(Some(true), alone::NOT_THERE, vec![]));
    assert!(at.entries().is_empty());
}

#[test]
fn the_pick_moves_by_hand_alone_and_enter_takes_no_other_once_its_worktree_is_gone() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (picker, cx) = app.add_window_view(|_, cx| Picker::new("/app".into(), None, cx));
    let said = std::rc::Rc::new(std::cell::Cell::new(0));
    cx.update(|window, cx| {
        window.activate_window();
        let said = said.clone();
        cx.subscribe(&picker, move |_, _: &Said, _| said.set(said.get() + 1)).detach();
    });
    let set = |cx: &mut VisualTestContext, names: &[&str]| {
        picker.update(cx, |p, cx| p.set(names.iter().map(|n| entry(n, "", 1)).collect(), 3, cx));
        cx.run_until_parked();
    };
    let picked = |cx: &mut VisualTestContext| picker.read_with(cx, |p, _| p.tree(p.lines().get(p.at)).map(|e| e.name.clone()));
    // A row comes to be under a mouse at rest: nobody pointed at it.
    set(cx, &["arusha", "moshi"]);
    let at = cx.debug_bounds("worktree-moshi").unwrap().center();
    cx.simulate_mouse_move(at + gpui::point(px(0.), px(300.)), None, Modifiers::default());
    set(cx, &["arusha"]);
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    picker.update(cx, |p, _| p.moved = false);
    set(cx, &["arusha", "moshi"]);
    assert_eq!(picked(cx).as_deref(), Some("arusha"));
    // Pointed at, it is picked.
    cx.simulate_mouse_move(at + gpui::point(px(3.), px(0.)), None, Modifiers::default());
    assert_eq!(picked(cx).as_deref(), Some("moshi"));
    // Keys that change no word keep it, and so does the system's text input ending a word that was not composed.
    press(cx, "left right home end");
    picker.update_in(cx, |p, window, cx| p.edited(window, cx));
    assert_eq!(picked(cx).as_deref(), Some("moshi"));
    // It is gone as Enter comes.
    set(cx, &["arusha", "kilwa"]);
    press(cx, "enter right");
    assert_eq!((picked(cx), said.get()), (None, 0));
    assert!(picker.read_with(cx, |p, _| p.menu.is_none()));
    press(cx, "down down");
    assert_eq!(picked(cx).as_deref(), Some("arusha"));
    set(cx, &["kilwa"]);
    press(cx, "up up");
    assert_eq!(picked(cx).as_deref(), Some("kilwa"));
    press(cx, "enter");
    assert_eq!(said.get(), 1);
}

#[test]
fn refreshing_scrolls_the_picked_worktree_into_view() {
    struct Bounded(Entity<Picker>);
    impl Render for Bounded {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(500.)).max_h(px(260.)).flex().flex_col().child(self.0.clone())
        }
    }
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, cx| Bounded(cx.new(|cx| Picker::new("/app".into(), None, cx))));
    let picker = view.read_with(cx, |v, _| v.0.clone());
    cx.update(|window, cx| {
        window.activate_window();
        let focus = picker.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    let set = |cx: &mut VisualTestContext, all: Vec<Entry>| {
        picker.update(cx, |p, cx| p.set(all, 1, cx));
        cx.run_until_parked();
    };
    let initial: Vec<_> = (0..6).map(|i| entry(&format!("w-{i:02}"), "", 1)).collect();
    set(cx, initial.clone());
    press(cx, "down down");
    assert_eq!(picker.read_with(cx, |p, _| p.tree(p.lines().get(p.at)).map(|e| e.name.clone())).as_deref(), Some("w-02"));
    let mut grown: Vec<_> = (0..20).map(|i| entry(&format!("a-{i:02}"), "", 1)).collect();
    grown.extend(initial);
    set(cx, grown.clone());
    let list = cx.debug_bounds("worktree-list").unwrap();
    let row = cx.debug_bounds("worktree-w-02").unwrap();
    assert_eq!(picker.read_with(cx, |p, _| p.tree(p.lines().get(p.at)).map(|e| e.name.clone())).as_deref(), Some("w-02"));
    assert!(picker.read_with(cx, |p, _| p.scroll.offset().y < px(0.)));
    assert!(row.top() >= list.top() && row.bottom() <= list.bottom(), "row {row:?} outside list {list:?}");
    // A reading that leaves the pick at the same place does not move the scroll.
    picker.update(cx, |p, cx| {
        p.scroll.set_offset(gpui::point(px(0.), px(0.)));
        p.set(grown, 1, cx);
    });
    cx.run_until_parked();
    assert_eq!(picker.read_with(cx, |p, _| p.scroll.offset().y), px(0.));
}
