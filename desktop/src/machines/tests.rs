use super::*;
use crate::{Catalog, Project, Thread, catalog::{Checkout, Day}};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::types::ConversationHead;
use std::{fs, os::unix::fs::PermissionsExt, process::Command, sync::Arc};

/// Reaches only the "machines" kept as folders in `$FAKE`; mini never answers.
const SSH: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in -o) shift 2;; -*) shift; [ "$1" = -- ] || continue;; *) target=$1; shift; break;; esac; done
[ "$1" = -- ] && shift
host=${target#*@}
[ -d "$FAKE/$host" ] || { echo "ssh: connect to host $host port 22: Operation timed out" >&2; exit 255; }
HOME=$FAKE/$host; export HOME; cd; exec sh -c "$*"
"#;

const MALLEE: &str = r#"#!/bin/sh
case "$1 $2" in
"worktrees --json") printf '[{"name":"mallee","branch":"main","main":true,"path":"/h/mallee"},{"name":"phone","branch":"phone-app","path":"/h/mallee.phone","changed":3,"ahead":2,"windows":[{"agent":"codex"}]}]';;
"worktree new") echo "$@" >"$HOME/asked"; echo "/h/mallee.$4";;
*) exit 2;;
esac
"#;

fn thread(pane: &str, title: &str, state: State, cwd: &str, machine: Option<&str>) -> Thread {
    Thread {
        head: ConversationHead { pane: pane.into(), asked: title.into(), agent: "codex".into(), cwd: cwd.into(), ..Default::default() },
        pane: Some(Arc::new(mallee::mux::Pane { id: pane.into(), ..Default::default() })),
        state,
        project: Some(0),
        remote: machine.map(|m| Checkout { machine: m.into(), branch: "phone-app".into() }),
        subs: vec![],
        day: Day::Today,
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

#[test]
fn a_machine_says_how_it_stands_and_a_worktree_what_it_holds() {
    let now = mallee::session::now() as u64;
    let m = |answers, latency_ms, last_seen| Machine { answers, latency_ms, last_seen, ..Default::default() };
    assert_eq!(standing(&m(Some(true), Some(18), Some(now)), false), "Online · 18 ms");
    assert_eq!(standing(&m(Some(false), None, Some(now - 2 * 86400)), false), "Offline · last seen 2 days ago");
    assert_eq!(standing(&m(Some(false), None, None), false), "Offline");
    assert_eq!(standing(&m(None, None, None), true), "Checking…");
    assert_eq!(standing(&m(None, None, None), false), "Not checked");
    assert_eq!([ago(now), ago(now - 60), ago(now - 7300)], ["just now", "1 minute ago", "2 hours ago"]);
    assert_eq!(work(&Worktree { changed: 3, ahead: 2, ..Default::default() }), "3 changed · 2 ahead");
    assert_eq!(work(&Worktree::default()), "");
}

/// Runs again in a process of its own, with a private home and the fake ssh first on its PATH.
#[test]
fn machines_are_listed_added_and_run_on_and_the_worktrees_here_keep_their_stacks() {
    if std::env::var_os("FAKE").is_none() {
        let top = std::env::temp_dir().join(format!("mallee-machines-{}", std::process::id()));
        let (home, fake, bin) = (top.join("home"), top.join("fake"), top.join("bin"));
        let here = home.join("src/mallee");
        for dir in [&here, &bin, &home.join("config/mallee"), &fake.join("lab"), &fake.join("box/.local/bin")] {
            fs::create_dir_all(dir).unwrap();
        }
        let git = |dir: &Path, args: &[&str]| {
            let ran = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output();
            assert!(ran.unwrap().status.success(), "git {args:?}");
        };
        git(&here, &["init", "-qb", "main"]);
        git(&here, &["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&top, &["clone", "-q", here.to_str().unwrap(), fake.join("box/src/mallee").to_str().unwrap()]);
        for (path, text) in [(bin.join("ssh"), SSH), (bin.join("codex"), "#!/bin/sh\n"), (fake.join("box/.local/bin/mallee"), MALLEE)] {
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ran = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env("FAKE", &fake)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("TMUX_TMPDIR", &top)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env_remove("MALLEE_MUX_TMUX_SOCKET")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap();
        assert!(ran.status.success(), "{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        return fs::remove_dir_all(top).unwrap();
    }
    let home = std::env::var("HOME").unwrap();
    let root = format!("{home}/src/mallee");
    machine::save("box", "dev@box", None).unwrap();
    machine::save("mini", "dev@mini", None).unwrap();
    machine::record_seen("mini", mallee::session::now() as u64 - 2 * 86400);

    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    app.update(|cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(crate::palette::open);
        cx.on_action(|_: &crate::Close, cx| crate::close(cx));
    });
    let threads = vec![
        thread("%1", "Make saving atomic", State::Working, &root, None),
        thread("%2", "Start the phone app", State::Waiting, "/h/mallee.phone", Some("box")),
    ];
    let koala = Thread { project: None, pane: None, ..thread("%9", "koala", State::Idle, "", None) };
    let projects = vec![Project { root: root.clone(), threads, other_checkouts: vec![] }];
    let (view, cx) = app.add_window_view(|_, _| Shell {
        data: Some(Catalog { projects, koala, waiting: false, unread: Default::default() }),
        ..Default::default()
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(1600.)));
    cx.run_until_parked();

    // Listed, each as it stands; what runs on one and its worktrees are under it.
    click(cx, "Machines");
    view.read_with(cx, |s, _| {
        let page = s.machines.as_ref().unwrap();
        let said: Vec<_> = page.machines.iter().map(|m| standing(m, page.asking.contains(&m.name))).collect();
        assert!(said[0].starts_with("Online · ") && said[0].ends_with(" ms"), "{said:?}");
        assert_eq!(said[1], "Offline · last seen 2 days ago");
        assert_eq!(page.folders["box"], "~/src/mallee");
    });
    assert!(cx.debug_bounds("run-Start the phone app").is_none());
    click(cx, "box");
    assert!(cx.debug_bounds("run-Start the phone app").is_some() && cx.debug_bounds("worktree-phone-app").is_some());
    assert!(cx.debug_bounds("run-Make saving atomic").is_none());

    // Run on it: a worktree made there with an agent in it and its first task.
    click(cx, "new-worktree-box");
    cx.simulate_input("phone login");
    let codex = view.read_with(cx, |s, _| s.machines.as_ref().unwrap().agents.iter().position(|a| a == "codex").unwrap());
    for _ in 0..=codex {
        click(cx, "With");
    }
    click(cx, "line-Task");
    cx.simulate_input("Add the login screen");
    click(cx, "Create");
    let asked = fs::read_to_string(format!("{}/box/asked", std::env::var("FAKE").unwrap())).unwrap();
    assert_eq!(asked, "worktree new ~/src/mallee phone-login --with codex --say Add the login screen\n");

    // Added only once it has answered, and an answer holds only for the target that was asked.
    click(cx, "line-SSH target");
    cx.simulate_input("dev@gone");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        let Test::Failed(why) = &s.machines.as_ref().unwrap().test else { panic!("gone answered") };
        assert!(why.contains("gone cannot be reached"), "{why}");
    });
    cx.simulate_keystrokes("backspace backspace backspace backspace");
    cx.simulate_input("lab");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("Add lab").is_some());
    cx.simulate_input("x");
    cx.run_until_parked();
    assert!(cx.debug_bounds("Add lab").is_none());
    cx.simulate_keystrokes("backspace enter");
    cx.run_until_parked();
    assert_eq!(machine::list().unwrap().len(), 2);
    click(cx, "Add lab");
    assert_eq!(machine::list().unwrap().iter().map(|m| m.ssh.as_str()).collect::<Vec<_>>(), ["dev@box", "dev@lab", "dev@mini"]);
    assert!(cx.debug_bounds("lab").is_some());

    // The stack of a worktree here: a layer on it, back to the base, the layer taken out.
    let layers = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, _| {
            let stack = s.machines.as_ref().unwrap().stack.as_ref().unwrap();
            assert!(!matches!(stack.said, Some(Err(_))), "{:?}", stack.said);
            stack.layers.iter().map(|l| (l.branch.clone(), l.current)).collect::<Vec<_>>()
        })
    };
    let (main, api) = ("main".to_owned(), "api".to_owned());
    click(cx, "box");
    click(cx, if cfg!(target_os = "macos") { "This Mac" } else { "This computer" });
    assert!(cx.debug_bounds("run-Make saving atomic").is_some());
    click(cx, "worktree-main");
    assert_eq!(layers(cx), [(main.clone(), true)]);
    assert!(cx.debug_bounds("take-out-main").is_none());
    click(cx, "New layer");
    cx.simulate_input("api");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(layers(cx), [(main.clone(), false), (api.clone(), true)]);
    click(cx, "layer-main");
    assert_eq!(layers(cx), [(main.clone(), true), (api, false)]);
    click(cx, "take-out-api");
    assert_eq!(layers(cx).len(), 2);
    click(cx, "take-out-api");
    assert_eq!(layers(cx), [(main, true)]);

    // ⌘W leaves the page before it closes anything else; ⌘K's Worktree opens it on a new one here.
    cx.simulate_keystrokes("secondary-w");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.machines.is_none()));
    click(cx, "Make saving atomic");
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("worktree switch");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_input("fix login");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(Path::new(&format!("{root}.fix-login")).is_dir());
    assert!(cx.debug_bounds("worktree-fix-login").is_some());

    // An agent's row opens its thread in place of the page.
    click(cx, "box");
    click(cx, "run-Start the phone app");
    view.read_with(cx, |s, _| {
        assert!(s.machines.is_none());
        assert_eq!(s.thread().unwrap().title(), "Start the phone app");
    });
}
