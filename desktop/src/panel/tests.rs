use super::*;
use crate::ThreadKey;
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{
    alone,
    notes,
    review::{Add, Open, Reviews},
};
use std::{collections::HashSet, fs, process::Command};
use crate::review::tests::{fixture, heading, open};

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
    app.update(|cx| cx.bind_keys([gpui::KeyBinding::new("cmd-alt-b", crate::TogglePanel, None)]));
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
    panel.read_with(cx, |p, _| assert_eq!(model::summary(&p.entries), Some(("1 file ·".into(), Some("+2".into()), Some("−1".into())))));
    click(cx, "panel-row-0");
    assert_eq!(opened.try_recv().unwrap(), Tab::Diff(file.clone()));
    click(cx, "panel-Review");
    panel.read_with(cx, |p, _| assert_eq!(p.open, 1));
    click(cx, "panel-row-0");
    assert_eq!(opened.try_recv().unwrap(), Tab::Diff(file.clone()));
    assert_eq!(active(cx), Some(Tab::Diff(file)));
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
    cx.simulate_keystrokes("cmd-alt-b");
    assert!(cx.debug_bounds("checkout-panel").is_some());
    cx.simulate_keystrokes("cmd-alt-b");
    assert!(cx.debug_bounds("checkout-panel").is_none());
    fs::remove_dir_all(top).unwrap();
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

