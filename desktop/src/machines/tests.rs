use super::*;
use crate::{Catalog, Project, Thread, catalog::{Checkout, Day}};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::types::ConversationHead;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

/// The page's threads that have not said their last yet.
pub(super) static WORKING: AtomicUsize = AtomicUsize::new(0);

/// Reaches only the "machines" kept as folders in `$FAKE`; mini never answers.
const SSH: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in -o) shift 2;; -*) shift; [ "$1" = -- ] || continue;; *) target=$1; shift; break;; esac; done
[ "$1" = -- ] && shift
host=${target#*@}
[ "$1" = -O ] && exit 1
echo "$host" >>"$FAKE/calls"
[ -d "$FAKE/$host" ] && [ ! -f "$FAKE/$host/away" ] || { echo "ssh: connect to host $host port 22: Operation timed out" >&2; exit 255; }
# As sshd does: no more than ten sessions at once.
n=0; for p in "$FAKE/open"/*; do kill -0 "${p##*/}" 2>/dev/null && n=$((n+1)); done
[ $n -lt 10 ] || { echo "mux_client_request_session: session request failed: Session open refused by peer" >&2; exit 255; }
mkdir -p "$FAKE/open"; : >"$FAKE/open/$$"; SSH_PID=$$; export SSH_PID
HOME=$FAKE/$host; export HOME; cd
# Ubuntu's dash stays in front of the one command it runs: killed as SSH_PID, it would leave that running, connected.
case "$*" in "'"*) exec sh -c "exec $*";; esac
exec sh -c "$*"
"#;

const MALLEE: &str = r#"#!/bin/sh
case "$1 $2" in
"worktrees --json") if [ "$3" = --inbox ]; then [ ! -f "$HOME/away" ] || kill "$SSH_PID"; cat "$HOME/says-${PWD##*/}" 2>/dev/null || echo '[]'; exit; fi
  if [ -f "$HOME/slow" ]; then mv "$HOME/slow" "$HOME/held"; while [ -f "$HOME/held" ]; do sleep 0.02; done; echo '[]'; exit; fi
  printf '[{"name":"mallee","branch":"main","main":true,"path":"/h/mallee"},{"name":"phone","branch":"phone-app","path":"/h/mallee.phone","changed":3,"ahead":2,"windows":[{"agent":"codex"}]}]';;
"worktree new") while [ -f "$HOME/hold" ]; do sleep 0.02; done; echo "$@" >"$HOME/asked"; echo "/h/mallee.$4";;
"worktree inbox-answer") echo "$@" >"$HOME/answered";;
*) exit 2;;
esac
"#;

pub(super) fn thread(pane: &str, title: &str, state: State, cwd: &str, machine: Option<&str>) -> Thread {
    Thread {
        head: ConversationHead { pane: pane.into(), asked: title.into(), agent: "codex".into(), cwd: cwd.into(), ..Default::default() },
        pane: Some(Arc::new(mallee::mux::Pane { id: pane.into(), ..Default::default() })),
        state,
        project: Some(0),
        remote: machine.map(|m| Checkout { machine: m.into(), branch: "phone-app".into() }),
        subs: vec![],
        day: Day::Today,
        started: 0,
    }
}

pub(super) fn tap(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

pub(super) fn until(cx: &mut VisualTestContext, what: &str, ready: impl Fn() -> bool) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if ready() {
            return cx.run_until_parked();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("waited for {what}");
}

pub(super) fn settle(cx: &mut VisualTestContext) {
    until(cx, "the page's threads", || WORKING.load(SeqCst) == 0);
}

/// A click, and all that comes of it.
pub(super) fn click(cx: &mut VisualTestContext, id: &'static str) {
    tap(cx, id);
    settle(cx);
}

fn click_cancel(cx: &mut VisualTestContext) {
    tap(cx, "Cancel");
}

fn enter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    settle(cx);
}

#[test]
fn a_machine_says_how_it_stands_and_a_worktree_what_it_holds() {
    let m = |answers, latency_ms| Machine { answers, latency_ms, ..Default::default() };
    assert_eq!(standing(&m(Some(true), Some(18)), false, false), "Online · 18 ms");
    assert_eq!(standing(&m(Some(false), None), false, true), "Offline");
    // A login refused or a slow answer is not offline.
    assert_eq!(standing(&m(Some(false), None), false, false), "No answer");
    assert_eq!(standing(&m(None, None), true, false), "Checking…");
    assert_eq!(standing(&m(None, None), false, false), "Not checked");
    // A choice no longer listed goes on from the first.
    let list = ["main".to_owned(), "side".to_owned()];
    assert_eq!(next(&list, None, false).as_deref(), Some("side"));
    assert_eq!(next(&list, list.last(), false), None);
    assert_eq!(next(&list, Some(&"gone".to_owned()), false).as_deref(), Some("side"));
    assert_eq!(next(&list, None, true).as_deref(), Some("main"));
    assert_eq!(work(&Worktree { changed: 3, ahead: 2, ..Default::default() }), "3 changed · 2 ahead");
    assert_eq!(work(&Worktree::default()), "");
}

/// Runs the test again in a process of its own, with a private home and the fake ssh first on its PATH: false once that
/// has passed.
pub(super) fn private() -> bool {
    if std::env::var_os("FAKE").is_none() {
        let top = std::env::temp_dir().canonicalize().unwrap().join(format!("mallee-machines-{}-{}", std::process::id(), std::thread::current().name().unwrap().len()));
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
        // As a clone has it: the base is origin's main.
        git(&here, &["remote", "add", "origin", "/nowhere"]);
        git(&here, &["update-ref", "refs/remotes/origin/main", "main"]);
        git(&here, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        git(&top, &["clone", "-q", here.to_str().unwrap(), fake.join("box/src/mallee").to_str().unwrap()]);
        for (path, text) in [(bin.join("ssh"), SSH), (bin.join("codex"), "#!/bin/sh\n"), (fake.join("box/.local/bin/mallee"), MALLEE)] {
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // A Mac's tmux is Homebrew's.
        let tmux = std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|p| p.join("tmux")).find(|p| p.exists()).unwrap();
        std::os::unix::fs::symlink(tmux, bin.join("tmux")).unwrap();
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
        fs::remove_dir_all(top).unwrap();
        return false;
    }
    true
}

#[test]
fn machines_are_listed_added_and_run_on_and_the_worktrees_here_keep_their_stacks() {
    if !private() {
        return;
    }
    let home = std::env::var("HOME").unwrap();
    let root = format!("{home}/src/mallee");
    machine::save("box", "dev@box", None).unwrap();
    machine::save("mini", "dev@mini", None).unwrap();
    let seen = |ssh: &str| {
        let hex: String = ssh.bytes().map(|b| format!("{b:02x}")).collect();
        Path::new(&home).join("config/mallee/reach").join(hex)
    };
    fs::create_dir_all(seen("dev@mini").parent().unwrap()).unwrap();
    let ago = (mallee::session::now() as u64 - 2 * 86400) * 1000;
    fs::write(seen("dev@mini"), format!(r#"{{"seen":{ago},"lost":null}}"#)).unwrap();
    let fake = std::path::PathBuf::from(std::env::var("FAKE").unwrap());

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
    let projects = vec![Project { root: root.clone(), threads }];
    let (view, cx) = app.add_window_view(|_, _| Shell {
        data: Some(Catalog { projects, koala, unread: Default::default() }),
        ..Default::default()
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(1600.)));
    cx.run_until_parked();

    // Listed, each as it stands; what runs on one and its worktrees are under it.
    click(cx, "Machines");
    view.read_with(cx, |s, _| {
        let page = s.machines.as_ref().unwrap();
        let said: Vec<_> = page.machines.iter().map(|m| standing(m, page.asking.contains(&m.name), s.there.offline.contains_key(&m.name))).collect();
        assert!(said[0].starts_with("Online · ") && said[0].ends_with(" ms"), "{said:?}");
        assert_eq!(said[1], "Offline");
        assert_eq!(s.there.offline["mini"].to_string(), "mini is offline. Last seen 2 days ago.");
        assert_eq!(page.folders["box"], "~/src/mallee");
    });
    assert!(cx.debug_bounds("run-Start the phone app").is_none());
    click(cx, "box");
    assert!(cx.debug_bounds("run-Start the phone app").is_some() && cx.debug_bounds("worktree-phone-app").is_some());
    assert!(cx.debug_bounds("run-Make saving atomic").is_none());
    // By the name you gave it, as in the sidebar.
    let named = |id: &str, name: &str, cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| {
            s.data.as_mut().unwrap().projects[0].threads[1].head.id = id.into();
            s.marks.names = vec![("t-2".into(), name.into())];
            cx.notify();
        });
        cx.run_until_parked();
    };
    named("t-2", "Phone", cx);
    assert!(cx.debug_bounds("run-Phone").is_some() && cx.debug_bounds("run-Start the phone app").is_none());
    named("", "", cx);

    // Read again while an earlier reading hangs, which then says its own: too late to be shown.
    let there = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.machines.as_ref().unwrap().machines[0].worktrees.len());
    fs::write(fake.join("box/slow"), "").unwrap();
    tap(cx, "Machines");
    until(cx, "box to hang", || fake.join("box/held").exists());
    tap(cx, "Machines");
    until(cx, "the second reading", || WORKING.load(SeqCst) == 1);
    assert_eq!(there(cx), 2);
    fs::remove_file(fake.join("box/held")).unwrap();
    settle(cx);
    assert_eq!(there(cx), 2);

    // A worktree that is there already: the form for an agent in it.
    let form = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let new = s.machines.as_ref().unwrap().new.as_ref()?;
            Some((new.machine.clone(), new.branch.read(cx).text(), new.with.clone()))
        })
    };
    click(cx, "worktree-main");
    assert_eq!(form(cx), Some(("box".into(), "main".into(), Some("claude".into()))));
    click(cx, "new-worktree-box");
    assert_eq!(form(cx), None);
    // box goes while a form under it is half filled: the form and box's worktrees stay. Back, it is read again by itself.
    click(cx, "new-worktree-box");
    cx.simulate_input("half");
    fs::write(fake.join("box/away"), "").unwrap();
    view.update(cx, |s, cx| s.read_machines(cx));
    settle(cx);
    let offline = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.there.offline.contains_key("box"));
    assert!(offline(cx) && there(cx) == 2);
    assert!(cx.debug_bounds("line-Branch").is_some());
    assert_eq!(form(cx), Some(("box".into(), "half".into(), None)));
    fs::remove_file(fake.join("box/away")).unwrap();
    fs::write(seen("dev@box"), format!(r#"{{"seen":{},"lost":null}}"#, mallee::session::now() * 1000)).unwrap();
    for _ in 0..3 {
        cx.executor().advance_clock(there::LOOK);
        cx.run_until_parked();
    }
    settle(cx);
    assert!(!offline(cx));
    assert_eq!(form(cx).unwrap().1, "half");
    click(cx, "new-worktree-box");

    // Run on it: a worktree made there with an agent in it and its first task.
    click(cx, "new-worktree-box");
    cx.simulate_input("phone login");
    // Any agent and its own branches: this computer's say nothing of what is there. A shell takes a command.
    let picked = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, _| {
            let new = s.machines.as_ref().unwrap().new.as_ref().unwrap();
            (new.machine.clone(), new.from.clone().unwrap_or_default(), new.with.clone().unwrap_or_default())
        })
    };
    let choose = |cx: &mut VisualTestContext, with: &str| {
        for _ in 0..20 {
            if picked(cx).2 == with {
                return;
            }
            click(cx, "With");
        }
        panic!("no {with} to pick");
    };
    choose(cx, "shell");
    assert!(cx.debug_bounds("line-Command").is_some() && cx.debug_bounds("line-Task").is_none());
    choose(cx, "claude");
    choose(cx, "codex");
    let mut from = vec![];
    for _ in 0..3 {
        click(cx, "From");
        from.push(picked(cx).1);
    }
    assert_eq!(from, ["main", "phone-app", ""]);
    click(cx, "line-Task");
    cx.simulate_input("Add the login screen");
    // While it is made, no other form takes its place, and what comes of it is said on its own.
    click(cx, if cfg!(target_os = "macos") { "This Mac" } else { "This computer" });
    fs::write(fake.join("box/hold"), "").unwrap();
    tap(cx, "Create");
    tap(cx, "new-worktree-");
    assert_eq!(picked(cx).0, "box");
    tap(cx, "Remove box…");
    tap(cx, "Remove box");
    assert!(machine::target("box").is_ok());
    click_cancel(cx);
    fs::remove_file(fake.join("box/hold")).unwrap();
    settle(cx);
    click(cx, if cfg!(target_os = "macos") { "This Mac" } else { "This computer" });
    let asked = fs::read_to_string(format!("{}/box/asked", std::env::var("FAKE").unwrap())).unwrap();
    assert_eq!(asked, "worktree new ~/src/mallee phone-login --with codex --say Add the login screen\n");

    // Added only once it has answered, and an answer holds only for the target that was asked.
    click(cx, "line-SSH target");
    cx.simulate_input("dev@gone");
    enter(cx);
    view.read_with(cx, |s, _| {
        let Test::Failed(why) = &s.machines.as_ref().unwrap().test else { panic!("gone answered") };
        assert!(why.contains("gone cannot be reached") && why.matches("ssh:").count() == 1, "{why}");
    });
    cx.simulate_keystrokes("backspace backspace backspace backspace");
    cx.simulate_input("lab");
    enter(cx);
    assert!(cx.debug_bounds("Add lab").is_some());
    cx.simulate_input("x");
    cx.run_until_parked();
    assert!(cx.debug_bounds("Add lab").is_none());
    cx.simulate_keystrokes("backspace");
    enter(cx);
    assert_eq!(machine::list().unwrap().len(), 2);
    // What follows the machines is told, so that who asks on the new one is shown.
    let (told, heard) = std::sync::mpsc::channel();
    let follows = view.update(cx, |s, _| s.there.follows.replace(told));
    click(cx, "Add lab");
    assert!(heard.try_recv().is_ok(), "the new machine is not followed");
    view.update(cx, |s, _| s.there.follows = follows);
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
    // A name git refuses stays to be put right.
    click(cx, "New layer");
    cx.simulate_input("api..");
    enter(cx);
    let naming = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let stack = s.machines.as_ref().unwrap().stack.as_ref().unwrap();
            (stack.name.as_ref().map(|(l, _)| l.read(cx).text()), matches!(stack.said, Some(Err(_))))
        })
    };
    assert_eq!(naming(cx), (Some("api..".into()), true));
    cx.simulate_keystrokes("backspace backspace");
    enter(cx);
    assert_eq!(naming(cx), (None, false));
    assert_eq!(layers(cx), [(main.clone(), false), (api.clone(), true)]);
    assert!(cx.debug_bounds("take-out-main").is_none());
    // A restack that stops for a conflict says so, and not that there is no branch to read the stack of.
    let git = |args: &[&str]| {
        let ran = Command::new("git").current_dir(&root).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
        assert!(ran.status.success(), "git {args:?} {}", String::from_utf8_lossy(&ran.stderr));
    };
    for branch in ["api", "main"] {
        git(&["checkout", "-q", branch]);
        fs::write(format!("{root}/file"), branch).unwrap();
        git(&["add", "file"]);
        git(&["commit", "-qm", branch]);
    }
    git(&["checkout", "-q", "api"]);
    click(cx, "Restack");
    let said = view.read_with(cx, |s, _| s.machines.as_ref().unwrap().stack.as_ref().unwrap().said.clone().unwrap().unwrap_err());
    assert!(said.starts_with("Stopped at api, on its way onto main: a conflict in file. ") && !said.contains("Rebasing ("), "{said}");
    // It stays said, its layer in hand, until it is undone: a second click, as what was resolved is lost.
    let halfway = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, _| {
            let stack = s.machines.as_ref().unwrap().stack.as_ref().unwrap();
            (stack.stopped.clone(), stack.layers.iter().filter(|l| l.current).map(|l| l.branch.clone()).collect::<Vec<_>>())
        })
    };
    for _ in 0..2 {
        assert_eq!(halfway(cx), (Some(api.clone()), vec![api.clone()]));
        assert!(cx.debug_bounds("Undo restack").is_some() && cx.debug_bounds("Restack").is_none());
        click(cx, "worktree-mallee");
        click(cx, "worktree-mallee");
    }
    click(cx, "Undo restack");
    assert_eq!(halfway(cx).0, Some(api.clone()));
    click(cx, "Click again to undo · what was resolved is lost");
    assert_eq!(halfway(cx), (None, vec![api.clone()]));
    git(&["branch", "-qf", "main", "origin/main"]);
    git(&["reset", "-q", "--hard", "origin/main"]);
    // While one stack is worked on, no other is opened over it and nothing of it is copied.
    let busy = |cx: &mut VisualTestContext, on: bool| {
        view.update(cx, |s, _| s.machines.as_mut().unwrap().stack.as_mut().unwrap().busy = on);
    };
    busy(cx, true);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("mine".into()));
    click(cx, "Copy PR commands");
    click(cx, "worktree-api");
    assert!(view.read_with(cx, |s, _| s.machines.as_ref().unwrap().stack.is_some()));
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("mine"));
    busy(cx, false);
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
    enter(cx);
    cx.simulate_input("fix login");
    let known = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.worktree_entries().iter().any(|e| e.branch == "fix-login"));
    assert!(!known(cx));
    enter(cx);
    assert!(Path::new(&format!("{root}.fix-login")).is_dir());
    for _ in 0..500 {
        settle(cx);
        if known(cx) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(known(cx), "⌘K has it too");
    assert!(cx.debug_bounds("worktree-fix-login").is_some());

    // From a thread in another checkout it starts from the branch there, once that is read.
    view.update(cx, |s, cx| {
        // One place at a time; ⌘W leaves the one shown.
        s.open_notes(cx);
        assert!(s.in_notes && s.machines.is_none());
        s.open_machines(At::New, cx);
        s.open_designs(cx);
        assert!(s.in_designs && s.machines.is_none());
        s.tree = Some(Worktree { path: format!("{root}.fix-login"), branch: "fix-login".into(), ..Default::default() });
        s.open_machines(At::New, cx);
        assert!(!s.in_notes && !s.in_designs && s.machines.is_some());
        s.create_worktree(cx);
        let said = s.machines.as_ref().unwrap().new.as_ref().unwrap().said.clone();
        assert!(said.unwrap().unwrap_err().starts_with("Still reading"));
    });
    settle(cx);
    assert_eq!(picked(cx).1, "fix-login");

    // Removed only once that is confirmed, and not while a sub from here is on it; nothing is asked of it.
    let known = || machine::list().unwrap().into_iter().map(|m| m.name).collect::<Vec<_>>();
    let calls = || fs::read_to_string(fake.join("calls")).unwrap().lines().filter(|l| *l == "lab").count();
    assert!(cx.debug_bounds("Remove …").is_none());
    click(cx, "Remove lab…");
    assert!(cx.debug_bounds("confirm-remove").is_some());
    click_cancel(cx);
    assert!(cx.debug_bounds("confirm-remove").is_none());
    // Escape is no as well, and so is folding the row it stands under.
    click(cx, "Remove lab…");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("confirm-remove").is_none());
    click(cx, "Remove lab…");
    click(cx, "lab");
    assert!(cx.debug_bounds("confirm-remove").is_none());
    assert_eq!(known(), ["box", "lab", "mini"]);
    let tmux = |args: &[&str]| assert!(Command::new("tmux").args(args).status().unwrap().success(), "tmux {args:?}");
    tmux(&["new-session", "-d", "-s", "subs", "sleep 600"]);
    for (key, value) in [("agent", "codex"), ("machine", "lab"), ("name", "phone-login")] {
        tmux(&["set-option", "-p", "-t", "subs", &format!("@mallee_{key}"), value]);
    }
    let asked = calls();
    click(cx, "Remove lab…");
    click(cx, "Remove lab");
    let said = view.read_with(cx, |s, _| s.machines.as_ref().unwrap().removing.as_ref().unwrap().said.clone().unwrap());
    assert_eq!(said, Err("phone-login, a sub started from here, runs on lab. Stop it first".into()));
    tmux(&["kill-session", "-t", "subs"]);
    assert!(known().contains(&"lab".into()) && seen("dev@lab").exists());
    assert_eq!(calls(), asked);
    click(cx, "Remove lab");
    assert_eq!(known(), ["box", "mini"]);
    assert!(cx.debug_bounds("lab").is_none() && cx.debug_bounds("confirm-remove").is_none() && !seen("dev@lab").exists());
    assert_eq!(calls(), asked);

    // A thread that turns up meanwhile is selected behind the page.
    view.update(cx, |s, cx| {
        (s.selected, s.document) = (None, None);
        s.offer_new_thread(cx);
        assert!(s.new_thread.is_some());
        s.open_machines(At::List, cx);
        assert!(!s.follow_new_thread(cx));
        assert!(s.selected.is_some() && s.machines.is_some());
    });
    settle(cx);

    // An agent's row opens its thread in place of the page.
    click(cx, "box");
    click(cx, "run-Start the phone app");
    view.read_with(cx, |s, _| {
        assert!(s.machines.is_none());
        assert_eq!(s.thread().unwrap().title(), "Start the phone app");
    });
}

#[test]
fn a_worktree_read_again_takes_its_new_branch() {
    let mut there = There::default();
    there.projects.insert("/a".into(), there::Followed::default());
    let machine = |branch: &str| Machine {
        name: "box".into(),
        answers: Some(true),
        worktrees: vec![Worktree { path: "/h/mallee".into(), branch: branch.into(), ..Default::default() }],
        ..Default::default()
    };
    assert!(there.hear("/a", machine("main")));
    assert!(!there.hear("/a", machine("main")));
    assert!(there.hear("/a", machine("other")));
    assert_eq!(there.projects["/a"].machines[0].worktrees[0].branch, "other");
}
