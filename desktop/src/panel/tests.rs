use super::*;
use crate::ThreadKey;
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{
    alone,
    notes::{self, Notes},
    review::{Add, Open, Reviews},
};
use std::{fs, process::Command};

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
    Notes::open(&notes::repo_dir_in(&repo).unwrap()).unwrap()
        .write("plan/save", Some("Saving notes".into()), None, "Notes".into(), None, "test", None).unwrap();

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
    let mut opened = cx.events::<Entry, _>(&panel);
    panel.read_with(cx, |p, _| {
        assert_eq!(p.visible.len(), 2, "{:?}", p.error);
        assert!(matches!(p.entries[0], Entry::Folder(_, true)));
    });
    click(cx, "panel-row-0");
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 3));
    click(cx, "panel-row-0");
    click(cx, "panel-filter");
    cx.simulate_input("stORE");
    cx.run_until_parked();
    panel.read_with(cx, |p, _| assert_eq!(p.visible.len(), 1));
    click(cx, "panel-row-0");
    assert_eq!(opened.try_recv().unwrap(), Entry::File("src/store.rs".into(), Some(mallee::alone::Change::Modified)));
    click(cx, "panel-Changes");
    click(cx, "panel-row-0");
    assert!(matches!(opened.try_recv().unwrap(), Entry::Changed(f) if (f.added, f.deleted) == (2, 1)));
    click(cx, "panel-Review");
    click(cx, "panel-row-0");
    assert!(matches!(opened.try_recv().unwrap(), Entry::Finding { at, .. } if at.line == 2 && !at.old));
    assert_eq!(reviews.on(&state.slug).state().unwrap(), before);
    click(cx, "panel-Notes");
    click(cx, "panel-row-0");
    assert!(matches!(opened.try_recv().unwrap(), Entry::Note { slug, .. } if slug == "plan/save"));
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
