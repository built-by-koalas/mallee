use super::*;
use crate::{Catalog, OpenPalette, Project, catalog::Day};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::types::ConversationHead;
use std::{fs, process::Command as Git};

fn thread(pane: &str, title: &str, agent: &str, state: State) -> Thread {
    Thread {
        head: ConversationHead {
            pane: pane.into(),
            asked: title.into(),
            agent: agent.into(),
            worktree: "atomic-save".into(),
            ..Default::default()
        },
        pane: None,
        state,
        project: None,
        remote: None,
        subs: vec![],
        day: Day::Today,
        started: 0,
    }
}

fn shell(app: &mut TestAppContext, tree: Option<mallee::places::Worktree>) -> (gpui::Entity<Shell>, &mut VisualTestContext) {
    app.set_global(Theme::dark());
    app.update(|cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(open);
    });
    let mut koala = thread("%9", "", "claude", State::Idle);
    koala.subs = vec![thread("%3", "s124 · relay-tests", "codex", State::Waiting)];
    let catalog = Catalog {
        projects: vec![
            Project {
                root: "/dev/null/mallee".into(),
                threads: vec![
                    thread("%1", "Make saving atomic", "codex", State::Working),
                    thread("%2", "review-50", "claude", State::Done),
                ],
            },
            Project {
                root: "/dev/null/wazo".into(),
                threads: vec![thread("%4", "Rotate relay keys", "agy", State::Idle)],
            },
        ],
        koala,
        unread: Default::default(),
    };
    let (view, cx) = app.add_window_view(|_, _| Shell {
        data: Some(catalog),
        selected: Some(ThreadKey::Pane("%1".into())),
        tree,
        ..Default::default()
    });
    // ⌘K is handled app-wide for the active window, focused field or none.
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    (view, cx)
}

fn titles(view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |s, cx| {
        let p = s.palette.as_ref().expect("palette open").read(cx);
        // New thread is always last; its own test reads it.
        p.shown.iter().map(|&i| p.get(i)).filter(|r| r.group != Group::New).map(|r| r.title.clone()).collect()
    })
}

fn picked(view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |s, cx| s.palette.as_ref().unwrap().read(cx).picked)
}

#[test]
fn keys_filter_move_open_a_thread_and_close() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    assert!(view.read_with(cx, |s, _| s.palette.is_some()), "not opened");
    cx.run_until_parked();
    assert!(cx.debug_bounds("palette").is_some());
    let all = titles(&view, cx);
    assert_eq!(all[..5], ["koala", "relay-tests", "Make saving atomic", "review-50", "Rotate relay keys"]);
    assert!(all.contains(&"Show right sidebar".to_string()) && all.contains(&"Open shell".to_string()));
    assert!(cx.debug_bounds("icon-mallee").is_some() && cx.debug_bounds("icon-agy").is_some());
    cx.simulate_input("RELAY");
    assert_eq!(titles(&view, cx), ["relay-tests", "Rotate relay keys"]);
    cx.simulate_keystrokes("down down up up down");
    assert_eq!(picked(&view, cx), 1);
    // Typing more keeps the picked row while it still fits.
    cx.simulate_input(" keys");
    assert_eq!(titles(&view, cx), ["Rotate relay keys"]);
    assert_eq!(picked(&view, cx), 0);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_none());
        assert_eq!(s.project, 1);
        assert_eq!(s.thread().unwrap().title(), "Rotate relay keys");
    });
    // ⌘K again toggles it; Esc closes it without acting.
    cx.simulate_keystrokes(&format!("{0} {0}", crate::PALETTE_KEY));
    assert!(view.read_with(cx, |s, _| s.palette.is_none()));
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("make");
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_none());
        assert_eq!(s.thread().unwrap().title(), "Rotate relay keys");
    });
}

#[test]
fn the_search_row_opens_it_and_the_mouse_runs_a_command_or_dismisses() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
        cx.simulate_click(at, Default::default());
        cx.run_until_parked();
    };
    click(cx, "Search");
    cx.simulate_input("right sidebar");
    assert_eq!(titles(&view, cx), ["Show right sidebar"]);
    click(cx, "palette-row-0");
    view.read_with(cx, |s, _| assert!(s.palette.is_none() && s.panel.is_some()));
    click(cx, "Search");
    let outside = cx.debug_bounds("palette").unwrap().bottom_left() + gpui::point(px(-20.), px(20.));
    cx.simulate_click(outside, Default::default());
    cx.run_until_parked();
    view.read_with(cx, |s, _| assert!(s.palette.is_none() && s.panel.is_some()));
}

#[test]
fn files_and_notes_are_read_in_the_background_and_open_as_tabs() {
    let top = std::env::temp_dir().join(format!("mallee-palette-{}", std::process::id()));
    let repo = top.join("mallee");
    fs::create_dir_all(repo.join("src")).unwrap();
    let git = |args: &[&str]| {
        let out = Git::new("git").args(args).current_dir(&repo).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-qb", "main"]);
    fs::write(repo.join("src/store.rs"), "fn save() {}\n").unwrap();
    git(&["add", "."]);
    let notes = notes::repo_dir_in(&repo).unwrap();
    fs::create_dir_all(notes.join("plan")).unwrap();
    fs::write(notes.join("plan/save.md"), "---\ntitle: Saving notes\n---\n\nAtomic\n").unwrap();
    let root = repo.to_str().unwrap();
    let tree = alone::checkout_status(root, root).unwrap();

    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, Some(tree));
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.run_until_parked();
    // Files and notes wait for a word.
    assert!(!titles(&view, cx).iter().any(|t| t == "store.rs" || t == "Saving notes"));
    cx.simulate_input("s");
    assert!(!titles(&view, cx).iter().any(|t| t == "store.rs"), "files wait for two letters");
    cx.simulate_input(" e");
    let found = titles(&view, cx);
    assert!(found.contains(&"Make saving atomic".to_string()));
    let file = found.iter().position(|t| t == "store.rs").unwrap();
    assert!(file < found.iter().position(|t| t == "Saving notes").unwrap());
    for _ in 0..file {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let store = repo.canonicalize().unwrap().join("src/store.rs");
    // The read is kept: opening again shows the files at once, with no second read.
    view.read_with(cx, |s, _| assert!(s.found.read.is_none() && s.found.tree.is_some()));
    assert_eq!(view.read_with(cx, |s, _| s.active_tab().cloned()), Some(Tab::File(store)));
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    view.read_with(cx, |s, cx| {
        assert!(s.found.read.is_none());
        assert!(!s.palette.as_ref().unwrap().read(cx).found.is_empty());
    });
    cx.simulate_input("saving notes");
    assert_eq!(titles(&view, cx), ["Saving notes"]);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |s, _| s.active_tab().cloned()), Some(Tab::Note("plan/save".into())));
    // The open tabs are offered next time, under Tabs & terminals.
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("store file");
    assert_eq!(titles(&view, cx), ["store.rs · file"]);
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn a_click_on_the_scrim_over_a_sidebar_row_only_dismisses() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    let row = cx.debug_bounds("review-50").unwrap().center();
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.run_until_parked();
    cx.simulate_click(row, Default::default());
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_none());
        assert_eq!(s.selected, Some(ThreadKey::Pane("%1".into())));
    });
}

#[test]
fn tab_moves_the_pick_and_window_keys_stay_behind_an_open_palette() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.on_action(|_: &crate::Close, cx| crate::close(cx));
    });
    let (view, cx) = shell(&mut app, None);
    let note = Tab::Note("plan".into());
    view.update(cx, |s, cx| s.open_tab(note.clone(), cx));
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_keystrokes("tab tab shift-tab");
    view.read_with(cx, |s, cx| {
        let p = s.palette.as_ref().unwrap().read(cx);
        assert_eq!(p.picked, 1);
    });
    assert!(cx.update(|window, cx| view.read(cx).palette.as_ref().unwrap().read(cx).focus.is_focused(window)));
    cx.simulate_keystrokes("secondary-alt-b ctrl-`");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_some() && s.panel.is_none());
        assert_eq!(s.active_tab(), Some(&note));
    });
    cx.simulate_keystrokes("secondary-w");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_none());
        assert_eq!(s.active_tab(), Some(&note));
    });
}

#[test]
fn closing_gives_focus_back_to_what_had_it() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    view.update(cx, |s, cx| {
        s.open_tab(Tab::Note("plan".into()), cx);
        s.toggle_panel(cx);
    });
    cx.run_until_parked();
    let filter = cx.debug_bounds("panel-filter").unwrap().center();
    cx.simulate_click(filter, Default::default());
    let before = cx.update(|window, cx| window.focused(cx)).expect("filter focused");
    let back = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx)) == Some(before.clone());
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.run_until_parked();
    assert!(!back(cx));
    cx.simulate_keystrokes("escape");
    assert!(back(cx), "Esc");
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.run_until_parked();
    let outside = cx.debug_bounds("palette").unwrap().bottom_left() + gpui::point(px(-20.), px(20.));
    cx.simulate_click(outside, Default::default());
    assert!(back(cx), "a click outside");
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("sidebar");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(back(cx), "Enter on a command");
}

#[test]
fn the_palette_key_opens_it_while_no_window_is_active() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    cx.deactivate_window();
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.palette.is_some()));
}

#[test]
fn ctrl_k_on_linux_opens_the_palette_but_stays_a_terminals_key() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    cx.update(|_, cx| cx.bind_keys(crate::bindings(false)));
    cx.simulate_keystrokes("ctrl-k");
    assert!(view.read_with(cx, |s, _| s.palette.is_some()));
    let ctrl_k = [gpui::Keystroke::parse("ctrl-k").unwrap()];
    let opens = |stack: &[&str], cx: &mut VisualTestContext| {
        let stack: Vec<_> = stack.iter().map(|c| gpui::KeyContext::parse(c).unwrap()).collect();
        cx.update(|_, cx| {
            let (found, _) = cx.key_bindings().borrow().bindings_for_input(&ctrl_k, &stack);
            found.iter().any(|b| b.action().partial_eq(&OpenPalette))
        })
    };
    assert!(opens(&["Palette"], cx));
    assert!(!opens(&["Terminal"], cx));
}

#[test]
fn open_shell_shows_a_shell_and_never_hides_it() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    for _ in 0..2 {
        cx.simulate_keystrokes(crate::PALETTE_KEY);
        cx.simulate_input("open shell");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |s, _| s.active_tab().cloned()), Some(Tab::Shell(1)));
    }
}

#[test]
fn a_new_name_shows_here_and_on_the_tab_and_clearing_it_brings_the_old_one_back() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    let named = |cx: &mut VisualTestContext, names: Vec<(String, String)>| {
        view.update(cx, |s, cx| {
            s.data.as_mut().unwrap().projects[0].threads[0].head.id = "n-1".into();
            s.marks.names = names;
            cx.notify();
        });
        cx.simulate_keystrokes(crate::PALETTE_KEY);
        cx.run_until_parked();
        let all = titles(&view, cx);
        cx.simulate_keystrokes("escape");
        all
    };
    assert!(named(cx, vec![("n-1".into(), "Atomic saves".into())]).contains(&"Atomic saves".to_owned()));
    assert!(cx.debug_bounds("tab-Atomic saves").is_some());
    assert!(named(cx, vec![]).contains(&"Make saving atomic".to_owned()));
    assert!(cx.debug_bounds("tab-Make saving atomic").is_some());
}

#[test]
fn new_thread_is_always_last_and_says_what_is_typed() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    let last = |view: &gpui::Entity<Shell>, cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let p = s.palette.as_ref().unwrap().read(cx);
            p.title(p.get(*p.shown.last().unwrap()))
        })
    };
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    assert_eq!(last(&view, cx), "New thread in mallee");
    cx.simulate_input("zzz nothing");
    assert_eq!(titles(&view, cx), Vec::<String>::new());
    assert_eq!(last(&view, cx), "New thread “zzz nothing” in mallee");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |s, cx| {
        assert!(s.palette.is_none());
        assert_eq!(s.new_thread.as_ref().unwrap().read(cx).draft_text(), "zzz nothing");
    });
}

#[test]
fn title_matches_come_first_a_thread_shows_its_conversation_and_review_opens() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    view.update(cx, |s, cx| {
        // The first only runs in a worktree named so.
        let threads = &mut s.data.as_mut().unwrap().projects[0].threads;
        threads[0].head.worktree = "review-fixes".into();
        s.open_tab(Tab::Review, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("review");
    let found = titles(&view, cx);
    assert_eq!(found[..2], ["review-50", "Make saving atomic"]);
    // Both shells' second line has the worktree's name.
    assert_eq!(found[found.len() - 3..], ["Review", "Open shell", "New shell"]);
    assert_eq!(picked(&view, cx), 0);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("saving");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.active_tab().is_none() && s.current_tabs().unwrap().other == [Tab::Review]));
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("review");
    cx.run_until_parked();
    let row = titles(&view, cx).iter().position(|t| t == "Review").unwrap();
    crate::review::tests::click(cx, format!("palette-row-{row}").leak());
    assert!(view.read_with(cx, |s, _| s.active_tab() == Some(&Tab::Review)));
}

#[test]
fn refreshing_without_the_picked_row_leaves_no_pick_until_the_person_picks_or_types() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    let none_picked = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let p = s.palette.as_ref().unwrap().read(cx);
            p.picked == p.shown.len()
        })
    };
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_keystrokes("down");
    assert_eq!(picked(&view, cx), 1);
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().koala.subs.clear();
        s.refresh_palette(cx);
    });
    cx.run_until_parked();
    assert!(none_picked(cx));
    // Moving the caret without changing the words leaves nothing picked.
    cx.simulate_keystrokes("left home end");
    assert!(none_picked(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_some());
        assert_eq!(s.selected, Some(ThreadKey::Pane("%1".into())));
    });
    // A second refresh keeps it unpicked.
    view.update(cx, |s, cx| s.refresh_palette(cx));
    cx.run_until_parked();
    assert!(none_picked(cx));
    // Picking by hand moves to the first row.
    cx.simulate_keystrokes("down");
    assert_eq!(picked(&view, cx), 0);
    // Losing a pick again and then typing picks the best match.
    cx.simulate_keystrokes("down down");
    assert_eq!(titles(&view, cx)[2], "review-50");
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads.pop();
        s.refresh_palette(cx);
    });
    cx.run_until_parked();
    assert!(none_picked(cx));
    cx.simulate_input("rotate");
    assert_eq!(titles(&view, cx), ["Rotate relay keys"]);
    assert_eq!(picked(&view, cx), 0);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.palette.is_none());
        assert_eq!(s.thread().unwrap().title(), "Rotate relay keys");
    });
}

#[test]
fn files_that_go_while_one_is_picked_neither_crash_nor_move_the_pick() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, None);
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    let palette = view.read_with(cx, |s, _| s.palette.clone().unwrap());
    let set = |cx: &mut VisualTestContext, files: std::ops::Range<usize>| {
        let file = |i: usize| Row::new(Group::Files, format!("zz{i}.rs"), String::new(), "", Go::Tab(Tab::File(format!("/zz{i}.rs").into())));
        palette.update(cx, |p, cx| p.set_found(Arc::new(files.map(file).collect()), cx));
    };
    set(cx, 0..100);
    cx.simulate_input("zz");
    cx.simulate_keystrokes("down down");
    assert_eq!(titles(&view, cx)[picked(&view, cx)], "zz2.rs");
    set(cx, 1..100);
    assert_eq!(titles(&view, cx)[picked(&view, cx)], "zz2.rs", "the file before it is gone");
    // Far down among the files, and all of them go while they are read again.
    cx.simulate_input("90");
    assert_eq!(titles(&view, cx), ["zz90.rs"]);
    set(cx, 0..0);
    assert!(titles(&view, cx).is_empty());
}
