use super::*;
use model::Group;
use crate::ThreadKey;
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{
    alone,
    notes,
    review::{Add, Open, Reviews},
};
use std::{collections::HashSet, fs, process::Command};
use crate::review::tests::{fixture, heading, open, outdate};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

#[test]
fn open_filter_browse_and_switch_checkout() {
    let top = std::env::temp_dir().join(format!("mallee-panel-{}", std::process::id()));
    fs::create_dir(&top).unwrap();
    let repo = top.join("notes");
    let checkout = top.join("notes.save");
    let git = |args: &[&str]| {
        let out = Command::new("git").args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
            .args(args).current_dir(&top).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-qb", "main", "notes"]);
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    fs::write(repo.join("src/store.rs"), "old\n").unwrap();
    git(&["-C", "notes", "add", "."]);
    git(&["-C", "notes", "commit", "-qm", "first"]);
    git(&["-C", "notes", "worktree", "add", "-qb", "save", "../notes.save"]);
    fs::write(checkout.join("src/store.rs"), "one\ntwo\n").unwrap();
    fs::create_dir(checkout.join("target")).unwrap();
    fs::write(checkout.join("target/store.rs"), "hidden").unwrap();
    git(&["-C", "notes.save", "commit", "-qam", "save"]);
    let reviews = Reviews::at(&checkout);
    let state = reviews.open(&Open::Range("main..HEAD".into())).unwrap();
    reviews.on(&state.slug).add(&Add {
        file: "src/store.rs".into(), line: 2, body: "Keep the draft".into(), ..Default::default()
    }).unwrap();
    let before = reviews.on(&state.slug).state().unwrap();
    let notes = notes::repo_dir_in(&repo).unwrap();
    fs::create_dir_all(notes.join("plan")).unwrap();
    fs::write(notes.join("plan/save.md"), "---\ntitle: Saving notes\n---\n\nNotes\n").unwrap();

    let tree = alone::checkout_status(repo.to_str().unwrap(), checkout.to_str().unwrap()).unwrap();
    assert_eq!((tree.added, tree.deleted), (2, 1));
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    app.update(|cx| cx.bind_keys(crate::bindings(cfg!(target_os = "macos"))));
    let (shell, cx) = app.add_window_view(|_, _| Shell {
        tree: Some(tree), hidden: true, selected: Some(ThreadKey::Pane("fixture".into())), ..Default::default()
    });
    cx.simulate_resize(size(px(1200.), px(800.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("checkout-panel").is_none());
    click(cx, "panel-toggle");
    assert_eq!(cx.debug_bounds("checkout-panel").unwrap().size.width, px(300.));
    let panel = shell.read_with(cx, |s, _| s.panel.clone().unwrap());
    let mut opened = cx.events::<Tab, _>(&panel);
    let active = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.active_tab().cloned());
    panel.read_with(cx, |p, _| {
        assert_eq!(p.visible.len(), 2, "{:?}", p.error);
        assert!(matches!(p.entries[0], Entry::Folder(_, true)));
    });
    click(cx, "panel-row-0");
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 3));
    click(cx, "panel-row-0");
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 2));
    click(cx, "panel-filter");
    cx.simulate_input("stORE");
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 1));
    // Moving the caret leaves the rows as they are; a modified Enter is not the panel's.
    cx.simulate_keystrokes("left cmd-enter");
    panel.read_with(cx, |p, _| assert_eq!((p.query.as_str(), p.filter.buf.at, p.visible.len()), ("stORE", 4, 1)));
    assert!(opened.try_recv().is_err());
    click(cx, "panel-row-0");
    let file = checkout.canonicalize().unwrap().join("src/store.rs");
    assert_eq!(opened.try_recv().unwrap(), Tab::File(file.clone()));
    assert_eq!(active(cx), Some(Tab::File(file.clone())));
    click(cx, "panel-Changes");
    panel.read_with(cx, |p, _| assert_eq!(model::summary(&p.entries, Group::Branch), Some(("1 file ·".into(), Some("+2".into()), Some("−1".into())))));
    click(cx, "panel-row-1");
    assert_eq!(opened.try_recv().unwrap(), Tab::Committed(file.clone()));
    click(cx, "panel-Review");
    panel.read_with(cx, |p, _| assert_eq!(p.open, 1));
    click(cx, "panel-row-0");
    // With no reading path, the page opens on the finding itself: its words, Resolve and a reply.
    assert!(opened.try_recv().is_err());
    assert_eq!(active(cx), Some(Tab::Review));
    assert_eq!(reviews.on(&state.slug).state().unwrap(), before);
    click(cx, "panel-Notes");
    click(cx, "panel-row-0");
    assert_eq!(opened.try_recv().unwrap(), Tab::Note("plan/save".into()));
    assert!(!notes.join("notes.db").exists(), "listing notes makes no database");
    // The same checkout again: Notes reads again, an agent may have written one; Files reads nothing.
    let tree = shell.read_with(cx, |s, _| s.tree.clone());
    shell.update(cx, |s, cx| s.set_tree(tree.clone(), cx));
    panel.read_with(cx, |p, _| assert!(p.read.is_some()));
    cx.run_until_parked();
    click(cx, "panel-Files");
    shell.update(cx, |s, cx| s.set_tree(tree, cx));
    panel.read_with(cx, |p, _| assert!(p.read.is_none()));
    shell.update(cx, |s, cx| s.set_tree(None, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-row-0").is_none());
    click(cx, "panel-toggle");
    assert!(cx.debug_bounds("checkout-panel").is_none());
    cx.simulate_keystrokes("secondary-alt-b");
    assert!(cx.debug_bounds("checkout-panel").is_some());
    cx.simulate_keystrokes("secondary-alt-b");
    assert!(cx.debug_bounds("checkout-panel").is_none());
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn a_finding_whose_line_changed_counts_as_it_stands() {
    let f = fixture("panel-outdated");
    let id = outdate(&f);
    let path = f.repo.to_str().unwrap();
    let tree = alone::checkout_status(path, path).unwrap();
    let listed = || {
        let read = model::read(&tree, Section::Review, &HashSet::new(), false).unwrap();
        let finding = read.entries.into_iter().find_map(|e| match e {
            Entry::Finding { state, outdated, .. } => Some((state, outdated)),
            _ => None,
        });
        (read.open, finding.unwrap())
    };
    assert_eq!(listed(), (1, ("open".into(), true)));
    Reviews::at(&f.repo).on(&f.slug).resolve(&id).unwrap();
    assert_eq!(listed(), (0, ("resolved".into(), true)));
}

#[test]
fn a_stop_clicked_in_the_panel_opens_the_review_there() {
    let f = fixture("panel");
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    click(cx, "panel-toggle");
    click(cx, "panel-Review");
    let panel = shell.read_with(cx, |s, _| s.panel.clone().unwrap());
    panel.read_with(cx, |p, _| {
        assert_eq!(p.stops, 3);
        assert_eq!(p.walk, Some((0, HashSet::new())));
        assert!(matches!(&p.entries[3], Entry::Heading { text, by } if text == "First pass" && by == "claude"));
    });
    // Another tab in front: the click brings the review back, at that stop.
    shell.update(cx, |s, cx| s.open_tab(Tab::Note("plan".into()), cx));
    click(cx, "panel-row-2");
    assert_eq!(shell.read_with(cx, |s, _| s.active_tab().cloned()), Some(Tab::Review));
    assert_eq!(heading(&view, cx), (2, "Replay a plan switch".into()));
    panel.read_with(cx, |p, _| assert_eq!(p.walk, Some((2, HashSet::from([0])))));
    // Another review picked in the tab is not the panel's path; closing the tab leaves no place on it.
    view.update(cx, |v, cx| {
        v.slug = Some(f.slug.clone());
        cx.notify();
    });
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(p.walk, None));
    view.update(cx, |v, cx| {
        v.slug = None;
        cx.notify();
    });
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert!(p.walk.is_some()));
    shell.update(cx, |s, cx| s.close_tab(cx));
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(p.walk, None));
}


#[test]
fn changes_lists_uncommitted_edits_above_the_branch_and_the_status_bar_sums_both() {
    let top = std::env::temp_dir().join(format!("mallee-panel-edits-{}", std::process::id()));
    let _ = fs::remove_dir_all(&top);
    fs::create_dir(&top).unwrap();
    let (repo, checkout) = (top.join("notes"), top.join("notes.save"));
    let git = |args: &[&str]| {
        let out = Command::new("git").args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
            .args(args).current_dir(&top).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-qb", "main", "notes"]);
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/store.rs"), "old\n").unwrap();
    fs::write(repo.join("src/notes.rs"), "a\nb\n").unwrap();
    git(&["-C", "notes", "add", "."]);
    git(&["-C", "notes", "commit", "-qm", "first"]);
    git(&["-C", "notes", "worktree", "add", "-qb", "save", "../notes.save"]);
    fs::write(checkout.join("src/store.rs"), "one\ntwo\n").unwrap();
    git(&["-C", "notes.save", "commit", "-qam", "save"]);
    // Not committed: an edit to a file the branch did not touch, and a new file.
    fs::write(checkout.join("src/notes.rs"), "a\nB\nc\n").unwrap();
    fs::write(checkout.join("src/draft.rs"), "1\n2\n3\n").unwrap();

    let tree = checkout_status(repo.to_str().unwrap(), checkout.to_str().unwrap()).unwrap();
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (shell, cx) = app.add_window_view(|_, _| Shell {
        tree: Some(tree), hidden: true, selected: Some(ThreadKey::Pane("fixture".into())), ..Default::default()
    });
    cx.simulate_resize(size(px(1200.), px(800.)));
    cx.run_until_parked();
    click(cx, "panel-toggle");
    let panel = shell.read_with(cx, |s, _| s.panel.clone().unwrap());
    let mut opened = cx.events::<Tab, _>(&panel);
    // Files marks the new file as added and the edited one as modified.
    panel.read_with(cx, |p, _| {
        assert_eq!(p.marks.get(Path::new("src/draft.rs")), Some(&Change::Added));
        assert_eq!(p.marks.get(Path::new("src/notes.rs")), Some(&Change::Modified));
    });
    click(cx, "panel-Changes");
    let changed = |p: &Panel| p.entries.iter().map(|e| match e {
        Entry::Count(g) => format!("{g:?}"),
        Entry::Changed(f, g) => format!("{g:?} {} +{} −{}", f.path.display(), f.added, f.deleted),
        e => panic!("{e:?}"),
    }).collect::<Vec<_>>();
    panel.read_with(cx, |p, _| {
        assert_eq!(changed(p), [
            "Uncommitted", "Uncommitted src/notes.rs +2 −1", "Uncommitted src/draft.rs +3 −0",
            "Branch", "Branch src/store.rs +2 −1",
        ], "{:?}", p.error);
        assert_eq!(model::summary(&p.entries, Group::Uncommitted), Some(("2 files ·".into(), Some("+5".into()), Some("−1".into()))));
    });
    // The bar's totals are the sum of every row Changes shows.
    let agree = |cx: &mut VisualTestContext| {
        let rows = panel.read_with(cx, |p, _| {
            model::totals(p.entries.iter().filter_map(|e| if let Entry::Changed(f, _) = e { Some(f) } else { None }))
        });
        let bar = shell.read_with(cx, |s, _| s.tree.as_ref().map(|t| (t.added, t.deleted)).unwrap());
        assert_eq!(bar, rows);
        bar
    };
    assert_eq!(agree(cx), (7, 2));
    // An uncommitted row opens the file's edits against HEAD; a branch row what the branch committed of it.
    let file = checkout.canonicalize().unwrap().join("src/notes.rs");
    click(cx, "panel-row-1");
    assert_eq!(opened.try_recv().unwrap(), Tab::Uncommitted(file));
    click(cx, "panel-row-4");
    assert_eq!(opened.try_recv().unwrap(), Tab::Committed(checkout.canonicalize().unwrap().join("src/store.rs")));
    // Enter opens the first file, not the count line above it, filtered or not.
    click(cx, "panel-filter");
    cx.simulate_keystrokes("enter");
    assert_eq!(opened.try_recv().unwrap(), Tab::Uncommitted(checkout.canonicalize().unwrap().join("src/notes.rs")));
    cx.simulate_input("store");
    cx.simulate_keystrokes("enter");
    assert_eq!(opened.try_recv().unwrap(), Tab::Committed(checkout.canonicalize().unwrap().join("src/store.rs")));
    cx.simulate_keystrokes("escape");
    // A rename the checkout's totals do not show is still read on the next poll.
    let same = shell.read_with(cx, |s, _| s.tree.clone());
    fs::rename(checkout.join("src/draft.rs"), checkout.join("src/plan.rs")).unwrap();
    assert_eq!(checkout_status(repo.to_str().unwrap(), checkout.to_str().unwrap()), same);
    shell.update(cx, |s, cx| s.set_tree(same.clone(), cx));
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(changed(p)[2], "Uncommitted src/plan.rs +3 −0"));
    // A folder closed while such a read runs stays closed.
    click(cx, "panel-Files");
    click(cx, "panel-row-0");
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 4));
    shell.update(cx, |s, cx| s.set_tree(same, cx));
    panel.update(cx, |p, cx| p.toggle("src".into(), cx));
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 1));
    click(cx, "panel-Changes");
    fs::rename(checkout.join("src/plan.rs"), checkout.join("src/draft.rs")).unwrap();
    // The shell's next read of the checkout reads Changes again, and the two still agree.
    fs::remove_file(checkout.join("src/draft.rs")).unwrap();
    let tree = checkout_status(repo.to_str().unwrap(), checkout.to_str().unwrap());
    shell.update(cx, |s, cx| s.set_tree(tree, cx));
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(changed(p).len(), 4));
    assert_eq!(agree(cx), (4, 2));
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn files_marks_an_uncommitted_edit_over_the_branchs_change() {
    let top = std::env::temp_dir().join(format!("mallee-panel-marks-{}", std::process::id()));
    let _ = fs::remove_dir_all(&top);
    fs::create_dir(&top).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git").args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
            .args(args).current_dir(&top).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-qb", "main", "notes"]);
    fs::write(top.join("notes/back.rs"), "old\n").unwrap();
    git(&["-C", "notes", "add", "."]);
    git(&["-C", "notes", "commit", "-qm", "first"]);
    git(&["-C", "notes", "worktree", "add", "-qb", "save", "../notes.save"]);
    let checkout = top.join("notes.save");
    fs::remove_file(checkout.join("back.rs")).unwrap();
    fs::write(checkout.join("kept.rs"), "1\n").unwrap();
    fs::write(checkout.join("gone.rs"), "2\n").unwrap();
    git(&["-C", "notes.save", "add", "-A"]);
    git(&["-C", "notes.save", "commit", "-qm", "save"]);
    fs::write(checkout.join("back.rs"), "new\n").unwrap();
    fs::write(checkout.join("kept.rs"), "1\n2\n").unwrap();
    fs::remove_file(checkout.join("gone.rs")).unwrap();
    let tree = checkout_status(top.join("notes").to_str().unwrap(), checkout.to_str().unwrap()).unwrap();
    let marks = model::read(&tree, Section::Files, &HashSet::new(), false).unwrap().marks;
    let mark = |path: &str| marks.get(Path::new(path)).copied();
    assert_eq!(mark("back.rs"), Some(Change::Added));
    assert_eq!(mark("gone.rs"), Some(Change::Deleted));
    // Added by the branch and edited again: still a new file.
    assert_eq!(mark("kept.rs"), Some(Change::Added));
    fs::remove_dir_all(top).unwrap();
}
