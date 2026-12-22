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
        waiting: true,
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
    cx.update(|window, _| window.activate_window());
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
    // New thread starts there; Escape in the sidebar then shows every worktree again.
    click(cx, "New thread in arusha");
    assert_eq!(view.read_with(cx, |s, cx| s.new_thread.as_ref().unwrap().read(cx).cwd.clone()), arusha);
    let focus_chip = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let focus = view.read(cx).filter_of(view.read(cx).project().unwrap()).unwrap().focus.clone();
            window.focus(&focus, cx);
        });
        cx.run_until_parked();
    };
    focus_chip(cx);
    press(cx, "escape");
    assert!(!shows(cx, "worktree-chip") && shows(cx, "Relay API"));

    // One on another machine: its thread, and no new one from here.
    let find = |cx: &mut VisualTestContext, typed: &str| {
        click(cx, "worktrees");
        cx.simulate_input(typed);
        cx.run_until_parked();
    };
    find(cx, "relay-live");
    press(cx, "enter");
    assert_eq!(rows(cx), [row("Relay API", None)]);
    assert!(shows(cx, "5 in other worktrees") && !shows(cx, "New thread in moshi") && !shows(cx, "New thread"));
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
    assert!(!shows(cx, "worktree-chip"));

    // Older threads are not left behind a folded Earlier; an empty worktree says so.
    find(cx, "kilwa");
    press(cx, "enter");
    assert!(shows(cx, "Old tabs"));
    find(cx, "plan-fixes");
    press(cx, "enter");
    assert!(rows(cx).is_empty() && shows(cx, "New thread in dodoma"));

    // Renamed from its row: the chip follows, the folder and branch stay.
    find(cx, "dodoma");
    press(cx, "right r");
    press(cx, "backspace backspace backspace backspace backspace backspace");
    cx.simulate_input("plans");
    press(cx, "enter");
    until(cx, "the new name", |cx| shows(cx, "New thread in plans"));
    assert!(Path::new(&dodoma).exists());
    press(cx, "escape");

    // Deleting is refused over work not committed, then does it, and the filter goes with the worktree.
    fs::write(format!("{dodoma}/note"), "x").unwrap();
    find(cx, "plans");
    press(cx, "right d");
    until(cx, "why it stays", |cx| shows(cx, "worktree-stays"));
    assert!(!shows(cx, "Delete"));
    press(cx, "enter escape");
    fs::remove_file(format!("{dodoma}/note")).unwrap();
    press(cx, "right d");
    until(cx, "Delete", |cx| shows(cx, "Delete"));
    assert!(Path::new(&dodoma).exists());
    click(cx, "Delete");
    until(cx, "the worktree gone", |cx| !shows(cx, "worktree-chip"));
    assert!(!Path::new(&dodoma).exists());
    assert_eq!(view.read_with(cx, |s, _| s.worktree_entries().iter().filter(|e| e.name == "plans").count()), 0);
    // The main one is not offered it.
    press(cx, "backspace backspace backspace backspace backspace");
    let main = view.read_with(cx, |s, _| s.worktree_entries().into_iter().find(|e| e.main && e.key.machine.is_empty()).unwrap());
    assert!(!Picker::can(&main, Do::Delete) && Picker::can(&main, Do::Rename) && Picker::can(&main, Do::Stack));
    press(cx, "escape");

    // ⌘K finds one by its branch. Open goes on to its first thread.
    view.update_in(cx, |s, window, cx| s.toggle_palette(window, cx));
    cx.run_until_parked();
    cx.simulate_input("factory-core");
    press(cx, "enter");
    assert!(shows(cx, "worktree-chip") && shows(cx, "New thread in arusha"));
    click(cx, "Show all worktrees");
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
}
