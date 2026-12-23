use super::*;
use crate::{Catalog, State, Theme, ThreadKey, catalog::Day};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};
use std::process::Command;

const PHONE: &str = "<!--\nnote 400x300 at 500,0\nnotes 400x300 at 0,0\n-->\n<style>p { color: red }</style>\n\
<section data-frame=\"notes\"><h1>Notes</h1><p>quiet</p></section>\n<section data-frame=\"note\"><h1>One</h1><div><b>x</b></div></section>\n";
const RELAY: &str = "<!--\nmap 800x600 at 0,0\n-->\n<script type=\"text/mermaid\">graph LR; mac --> relay</script>\n\
<section data-frame=\"map\"><h1>Relay</h1><p>checks</p></section>\n";

struct Fixture {
    top: PathBuf,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.top).ok();
    }
}

/// A repository of its own, with a canvas and a system unless `bare`.
fn fixture(name: &str, bare: bool) -> Fixture {
    let top = std::env::temp_dir().join(format!("mallee-designs-{name}-{}", std::process::id()));
    std::fs::create_dir(&top).unwrap();
    assert!(Command::new("git").args(["init", "-qb", "main"]).arg(&top).status().unwrap().success());
    let dir = design::repo_dir_in(&top).unwrap();
    if !bare {
        let mut store = Designs::open(&dir).unwrap();
        store.write("systems/relay", RELAY.into(), "claude", None).unwrap();
        store.write("phone", PHONE.into(), "claude", None).unwrap();
    }
    Fixture { top, dir }
}

/// Stands in for Chrome: each frame's h1 and what follows it, at places of their own, and a small picture.
fn drawn(html: &str, dir: &Path, frame: &str, dark: bool, _: bool) -> Result<(PathBuf, Vec<Element>), String> {
    let body = html.split_once(&format!("data-frame=\"{frame}\"")).ok_or("no such frame")?.1.split_once("</section>").unwrap().0;
    let element = |path: &[usize], name: &str, at: [f32; 4]| {
        let tag = body.split_once(&format!("<{name}"));
        let mark = tag.and_then(|(_, r)| r.split_once('>')?.0.split('"').nth(1)).map(str::to_owned);
        let words = tag.and_then(|(_, r)| Some(r.split_once('>')?.1.split_once("</")?.0)).filter(|w| !w.contains('<'));
        let look = |words: &str| design::Text {
            words: words.split_whitespace().collect::<Vec<_>>().join(" "),
            at,
            size: 20.,
            line: 24.,
            weight: 600.,
            family: "serif".into(),
            color: [0, 0, 0, 255],
            behind: [255; 4],
        };
        Element { path: path.into(), name: name.into(), at, radius: 0., mark, text: words.map(look) }
    };
    let second = if body.contains("<div") { "div" } else { "p" };
    let png = dir.join(format!("../fake-{frame}-{dark}.png"));
    image::RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255])).save(&png).map_err(|e| e.to_string())?;
    let whole = Element { path: vec![], name: "section".into(), at: [0., 0., 400., 300.], radius: 0., mark: None, text: None };
    Ok((png, vec![whole, element(&[0], "h1", [20., 20., 200., 24.]), element(&[1], second, [20., 100., 200., 40.])]))
}

/// The shell on the fixture's project, its Designs open.
fn open<'a>(f: &Fixture, app: &'a mut TestAppContext) -> (Entity<Shell>, Entity<DesignsView>, &'a mut VisualTestContext) {
    app.set_global(Theme::dark());
    app.update(|cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(|_: &crate::Close, cx| crate::close(cx));
    });
    let head = |id: &str| {
        let mut head =
            mallee::types::ConversationHead { cwd: f.top.to_str().unwrap().into(), pane: format!("%{id}"), ..Default::default() };
        head.conv.id = id.into();
        head.asked = "Start the phone app".into();
        head
    };
    let thread = |id, project| crate::Thread {
        head: head(id),
        pane: None,
        state: State::Idle,
        project,
        remote: None,
        subs: vec![],
        day: Day::Today,
        started: 0,
    };
    let data = Catalog {
        projects: vec![crate::Project {
            root: f.top.to_str().unwrap().into(),
            threads: vec![thread("1", Some(0)), thread("2", Some(0))],
        }],
        koala: thread("3", None),
        unread: Default::default(),
    };
    let first = data.projects[0].threads[0].key();
    let (shell, cx) = app.add_window_view(|_, _| Shell { data: Some(data), selected: Some(first), ..Default::default() });
    cx.simulate_resize(size(px(1440.), px(900.)));
    shell.update(cx, |s, cx| {
        s.open_designs(cx);
        s.designs.as_ref().unwrap().update(cx, |v, _| (v.draw, v.can_draw) = (drawn, || true));
    });
    cx.run_until_parked();
    let view = shell.read_with(cx, |s, _| s.designs.clone().unwrap());
    (shell, view, cx)
}

fn click(cx: &mut VisualTestContext, id: &str) {
    // debug_bounds takes a name that lasts; a test's few are leaked.
    let bounds = cx.debug_bounds(id.to_owned().leak()).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

/// Clicks a point of a frame, in the frame's own pixels.
fn click_in(cx: &mut VisualTestContext, view: &Entity<DesignsView>, frame: &str, x: f32, y: f32) {
    let p = view.read_with(cx, |v, _| {
        let [x, y, ..] = v.placed(v.frame(frame).unwrap(), [x, y, 0., 0.]);
        v.area.get().origin + point(px(x), px(y))
    });
    cx.simulate_mouse_move(p, None, Modifiers::default());
    cx.simulate_click(p, Default::default());
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn write_text(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// The next look at the designs.
fn look(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
}

fn notice(cx: &mut VisualTestContext, view: &Entity<DesignsView>) -> String {
    view.read_with(cx, |v, _| v.notice.clone().unwrap_or_default())
}

#[test]
fn frames_are_shown_fitted_picked_copied_and_moved_about() {
    let f = fixture("shown", false);
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    // The last written is open, all its frames drawn and in view, their names above them.
    let canvas = cx.debug_bounds("designs-canvas").unwrap();
    for frame in ["designs-frame-notes", "designs-frame-note"] {
        let at = cx.debug_bounds(frame).unwrap();
        assert!(at.left() > canvas.left() && at.right() < canvas.right() && at.bottom() < canvas.bottom());
        assert!(cx.debug_bounds(frame.replace("frame", "name").leak()).unwrap().bottom() <= at.top());
    }
    view.read_with(cx, |v, _| assert!(v.shots.len() == 2 && v.shots.values().all(|s| s.image.is_some() && s.of == (1, false))));
    // Nothing to copy until an element is picked; then it goes with the styles.
    keys(cx, "secondary-c");
    assert_eq!(notice(cx, &view), "Select an element to copy first.");
    click_in(cx, &view, "notes", 30., 30.);
    assert_eq!(view.read_with(cx, |v, _| v.picked_words()).as_deref(), Some("notes  ›  Heading"));
    assert!(cx.debug_bounds("designs-picked").is_some());
    keys(cx, "secondary-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, "<style>p { color: red }</style>\n<h1>Notes</h1>\n");
    // A drag moves the canvas and picks nothing else; a zoom keeps the point under the pointer.
    let (from, by) = (canvas.origin + point(px(30.), px(30.)), point(px(40.), px(25.)));
    let before = view.read_with(cx, |v, _| v.at);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + by, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(from + by, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!((v.at, v.picked.is_some()), (point(before.x + 40., before.y + 25.), true)));
    let under = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| (200. - v.at.x) / v.zoom);
    let was = under(cx);
    view.update(cx, |v, cx| v.zoom_to(2., point(200., 100.), cx));
    assert!((under(cx) - was).abs() < 0.01);
    keys(cx, "!");
    view.read_with(cx, |v, _| assert_eq!((v.at, v.zoom), (before, 1.)));
    // ⌘W goes back to the thread and nothing is read for the canvas meanwhile; the sidebar opens it as it was.
    keys(cx, "secondary-w");
    assert!(cx.debug_bounds("designs-canvas").is_none());
    assert!(view.read_with(cx, |v, _| v.watching.is_none()));
    click(cx, "sidebar-designs");
    assert!(view.read_with(cx, |v, _| v.watching.is_some() && v.picked.is_some()));
    // What belongs to a thread shows the thread: its panel, and the panel again without hiding it.
    for _ in 0..2 {
        shell.update(cx, |s, cx| {
            s.open_designs(cx);
            s.toggle_panel(cx);
            assert!(!s.in_designs && s.panel.is_some());
        });
    }
    shell.update(cx, |s, cx| s.open_designs(cx));
    cx.run_until_parked();
    // A tab opened leaves it.
    shell.update(cx, |s, cx| {
        s.open_tab(crate::tabs::Tab::Review, cx);
        assert!(!s.in_designs);
        s.close_tab(cx);
        s.open_designs(cx);
    });
    cx.run_until_parked();
    // A thread clicked in the sidebar leaves it too.
    shell.update(cx, |s, cx| s.select(ThreadKey::Pane("%2".into()), cx));
    assert!(!shell.read_with(cx, |s, _| s.in_designs));
    // New thread takes its place, and gives it back.
    shell.update(cx, |s, cx| {
        s.open_new_thread(false, "", cx);
        assert!(!s.in_designs && s.new_thread.is_some());
        s.open_designs(cx);
        s.offer_new_thread(cx);
        assert!(s.in_designs && s.new_thread.is_none());
        // Notes and Designs are one place: each takes the other's.
        s.open_notes(cx);
        assert!(s.in_notes && !s.in_designs);
        s.open_designs(cx);
        assert!(s.in_designs && !s.in_notes);
    });
}

#[test]
fn a_comment_is_a_thread_on_its_element_read_answered_and_resolved() {
    let f = fixture("comments", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    keys(cx, "c");
    click_in(cx, &view, "notes", 30., 30.);
    write_text(cx, "Too loud");
    // Clicked elsewhere, the words go along.
    click_in(cx, &view, "notes", 30., 120.);
    assert_eq!(view.read_with(cx, |v, _| v.input.buf.text.clone()), "Too loud");
    // Sent, its pin is at its element before the picture is drawn again with its mark, and after.
    let height = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.pins()[0].1[1]);
    view.update(cx, |v, _| v.draw = |_, _, _, _, _| Err("Not now.".into()));
    keys(cx, "enter");
    let before = height(cx);
    view.update(cx, |v, _| v.draw = drawn);
    view.update(cx, |v, cx| v.draw_again(cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.shots["notes"].elements.iter().any(|e| e.mark.is_some())));
    assert_eq!(before, height(cx));
    let store = Designs::open(&f.dir).unwrap();
    let said =
        |store: &Designs| store.comments(Some("phone")).unwrap().into_iter().map(|c| (c.by, c.text, c.frame, c.mark)).collect::<Vec<_>>();
    assert_eq!(said(&store), [("you".into(), "Too loud".into(), "notes".into(), "c1".into())]);
    assert!(store.read("phone").unwrap().unwrap().html.contains("<p data-c=\"c1\">quiet"));
    // Its thread is open beside its pin, past the frame's right edge at the element's height.
    let pin = cx.debug_bounds("designs-pin-1").unwrap();
    let frame = cx.debug_bounds("designs-frame-notes").unwrap();
    assert!(
        pin.left() >= frame.right() && pin.top() > frame.top() + px(90.) && cx.debug_bounds("designs-thread").unwrap().left() > pin.right()
    );
    // The pin closes and opens it, beside a text being edited too; a frame's name picks the frame.
    click(cx, "designs-pin-1");
    assert!(cx.debug_bounds("designs-thread").is_none());
    click(cx, "designs-name-notes");
    assert_eq!(view.read_with(cx, |v, _| v.picked_words()).as_deref(), Some("notes  ›  Frame"));
    keys(cx, "t");
    click_in(cx, &view, "notes", 30., 30.);
    click(cx, "designs-pin-1");
    assert!(cx.debug_bounds("designs-thread").is_some() && cx.debug_bounds("designs-text").is_some());
    keys(cx, "escape v");
    // An agent answers: seen on the next look. Then a reply, which a stray click does not lose.
    let mut store = store;
    store.reply("phone", 1, "Quieter now", "claude").unwrap();
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.pins()[0].0.len()), 2);
    click(cx, "designs-reply");
    write_text(cx, "Thanks");
    click_in(cx, &view, "note", 30., 30.);
    assert!(notice(cx, &view).starts_with("Send or cancel"));
    keys(cx, "enter");
    assert_eq!(said(&store).iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["Too loud", "Quieter now", "Thanks"]);
    // The element gone, the thread stays on its frame.
    let html = store.read("phone").unwrap().unwrap().html;
    store.write("phone", html.replace("<p data-c=\"c1\">quiet</p>", ""), "claude", None).unwrap();
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.pins()[0].0[0].detached) && cx.debug_bounds("designs-pin-1").is_some());
    // Resolved by an agent under a reply being written: its words are kept.
    let id = store.comment("phone", "note", &[0], "Too small", "claude", store.read("phone").unwrap().unwrap().version).unwrap();
    look(cx);
    view.update(cx, |v, cx| {
        (v.open, v.writing) = (Some(id), Some(Writing::Reply(id)));
        v.input.replace(None, "It is");
        cx.notify();
    });
    store.resolve(id).unwrap();
    look(cx);
    assert_eq!(view.read_with(cx, |v, _| v.kept.as_ref().map(|k| k.words.clone())).as_deref(), Some("It is"));
    assert!(cx.debug_bounds("designs-kept").is_some());
    keys(cx, "escape");
    click(cx, "designs-pin-1");
    click(cx, "designs-resolve");
    assert!(said(&store).is_empty() && cx.debug_bounds("designs-pin-1").is_none() && cx.debug_bounds("designs-thread").is_none());
}

#[test]
fn a_text_is_edited_in_place_and_never_over_a_newer_version() {
    let f = fixture("text", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let html = |f: &Fixture| std::fs::read_to_string(f.dir.join("phone.mled")).unwrap();
    keys(cx, "t");
    // Only a text alone.
    click_in(cx, &view, "note", 30., 120.);
    assert!(notice(cx, &view).starts_with("Only an element holding text"));
    click_in(cx, &view, "notes", 30., 30.);
    let field = cx.debug_bounds("designs-text").unwrap();
    let frame = cx.debug_bounds("designs-frame-notes").unwrap();
    assert!(field.left() >= frame.left() && field.right() <= frame.right() && field.top() >= frame.top());
    write_text(cx, " & plans");
    // Its words stay up until its own frame is drawn with them, whichever frame is drawn first.
    cx.update(|window, cx| window.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx));
    while cx.executor().tick() {
        view.read_with(cx, |v, _| assert!(v.writing.is_some() || v.shots["notes"].of.0 == 2));
    }
    assert!(html(&f).contains("<h1>Notes &amp; plans</h1>"));
    assert!(cx.debug_bounds("designs-text").is_none());
    view.read_with(cx, |v, _| {
        assert_eq!(v.shots["notes"].of.0, 2);
        assert!(v.writing.is_none() && v.saved.is_none());
    });
    // Esc leaves it as it was, a click elsewhere keeps it.
    click_in(cx, &view, "note", 30., 30.);
    write_text(cx, "!");
    keys(cx, "escape");
    assert!(html(&f).contains("<h1>One</h1>"));
    click_in(cx, &view, "note", 30., 30.);
    write_text(cx, " more");
    click_in(cx, &view, "note", 300., 250.);
    assert!(html(&f).contains("<h1>One more</h1>"));
    // An agent wrote meanwhile: refused, and what was typed is kept.
    click_in(cx, &view, "note", 30., 30.);
    write_text(cx, "?");
    std::fs::write(f.dir.join("phone.mled"), html(&f).replace("quiet", "loud")).unwrap();
    keys(cx, "enter");
    assert!(view.read_with(cx, |v, _| v.kept.as_ref().is_some_and(|k| k.why.starts_with("The design changed meanwhile"))));
    assert!(cx.debug_bounds("designs-kept").is_some());
    assert!(html(&f).contains("<h1>One more</h1>") && html(&f).contains("loud"));
    let words =
        |cx: &mut VisualTestContext| view.read_with(cx, |v, _| (v.input.buf.text.clone(), v.kept.as_ref().map(|k| k.words.clone())));
    assert_eq!(words(cx), (String::new(), Some("One more?".into())));
    // Another design would lose sight of them.
    view.update(cx, |v, cx| v.show(v.place.clone(), Some("systems/relay".into()), cx));
    assert_eq!(view.read_with(cx, |v, _| v.slug.clone()).as_deref(), Some("phone"));
    look(cx);
    // The text clicked again has them back, saved by Enter alone.
    click_in(cx, &view, "note", 30., 30.);
    assert_eq!(words(cx), ("One more?".into(), None));
    click_in(cx, &view, "note", 300., 250.);
    assert!(html(&f).contains("<h1>One more</h1>") && words(cx).0 == "One more?");
    keys(cx, "enter");
    assert!(html(&f).contains("<h1>One more?</h1>") && html(&f).contains("loud"));
    // Written while typed, and seen before it is sent: the same. What the text says now is not written over unasked.
    click_in(cx, &view, "note", 30., 30.);
    write_text(cx, "!");
    std::fs::write(f.dir.join("phone.mled"), html(&f).replace("One more?", "Two")).unwrap();
    look(cx);
    keys(cx, "enter");
    assert_eq!(words(cx).1.as_deref(), Some("One more?!"));
    look(cx);
    click_in(cx, &view, "note", 30., 30.);
    assert!(notice(cx, &view).starts_with("It says “Two” now") && html(&f).contains("<h1>Two</h1>"));
    keys(cx, "enter");
    assert!(html(&f).contains("<h1>One more?!</h1>"));
    // Another element is in its place by then: still the design's newer version, and the words are kept.
    click_in(cx, &view, "note", 30., 30.);
    write_text(cx, " So");
    let before = html(&f);
    std::fs::write(f.dir.join("phone.mled"), before.replace("<h1>One more?!</h1>", "<h2>One more?!</h2>")).unwrap();
    keys(cx, "enter");
    assert_eq!(words(cx).1.as_deref(), Some("One more?! So"));
    assert!(view.read_with(cx, |v, _| v.kept.as_ref().is_some_and(|k| k.why.starts_with("The design changed meanwhile"))));
    std::fs::write(f.dir.join("phone.mled"), before).unwrap();
    keys(cx, "escape");
    look(cx);
    // Its text taken out of the design while typed: the words are kept to copy.
    click_in(cx, &view, "note", 30., 30.);
    write_text(cx, " Yes");
    std::fs::write(f.dir.join("phone.mled"), html(&f).replace("<h1>One more?!</h1>", "")).unwrap();
    look(cx);
    click(cx, "designs-copy-kept");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("One more?! Yes"));
    assert_eq!(words(cx), (String::new(), None));
}

#[test]
fn spaces_alone_changed_leave_no_field_waiting() {
    let f = fixture("spaces", false);
    Designs::open(&f.dir).unwrap().write("phone", PHONE.replace("<h1>One", "<h1>One  two"), "claude", None).unwrap();
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    keys(cx, "t");
    click_in(cx, &view, "note", 30., 30.);
    assert_eq!(view.read_with(cx, |v, _| v.input.buf.text.clone()), "One two");
    keys(cx, "backspace backspace backspace");
    write_text(cx, " two");
    keys(cx, "enter");
    assert!(view.read_with(cx, |v, _| v.writing.is_none() && v.saved.is_none() && v.notice.is_none()));
}

#[test]
fn words_for_a_design_left_are_sent_before_another_project_is_shown() {
    let (f, other) = (fixture("draft", false), fixture("draft-other", false));
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    keys(cx, "c");
    click_in(cx, &view, "notes", 30., 30.);
    write_text(cx, "Too loud");
    shell.update(cx, |s, cx| {
        s.leave_designs(cx);
        let root = other.top.to_str().unwrap().into();
        s.data.as_mut().unwrap().projects.push(crate::Project { root, threads: vec![] });
        s.project = 1;
        s.open_designs(cx);
    });
    cx.run_until_parked();
    let root = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.place.1.clone());
    assert!(root(cx) == f.top && notice(cx, &view).starts_with("Send or cancel"));
    keys(cx, "enter");
    assert_eq!(Designs::open(&f.dir).unwrap().comments(None).unwrap()[0].text, "Too loud");
    assert_eq!(root(cx), other.top);
    assert!(view.read_with(cx, |v, _| v.shelf().is_some_and(|s| s.dir == other.dir)));
}

#[test]
fn no_more_frames_are_drawn_at_once_however_fast_designs_are_switched() {
    let f = fixture("switched", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let mut most = 0;
    for n in 0..40 {
        let slug = if n % 2 == 0 { "systems/relay" } else { "phone" };
        view.update(cx, |v, cx| v.show(v.place.clone(), Some(slug.into()), cx));
        // On to the next as soon as this one's frames are being drawn.
        while !view.read_with(cx, |v, _| v.shots.values().any(|s| s.busy)) && cx.executor().tick() {}
        most = most.max(view.read_with(cx, |v, _| v.drawing));
    }
    assert!((1..=DRAWING).contains(&most), "{most}");
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.drawing == 0 && v.shots.len() == 2 && v.shots.values().all(|s| s.image.is_some())));
    // A frame taken out of the design takes its picture along.
    let html = PHONE.replace("note 400x300 at 500,0\n", "");
    Designs::open(&f.dir).unwrap().write("phone", html, "claude", None).unwrap();
    look(cx);
    assert_eq!(view.read_with(cx, |v, _| v.shots.keys().cloned().collect::<Vec<_>>()), ["notes"]);
}

#[test]
fn a_chrome_that_always_fails_is_tried_once_a_pause_for_each_frame() {
    static TRIED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let tried = || TRIED.load(std::sync::atomic::Ordering::Relaxed);
    let f = fixture("failing", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    // Forty frames, all in view.
    let html = |n: usize| {
        let (rows, sections): (Vec<_>, Vec<_>) = (0..40)
            .map(|k| {
                (format!("f{k} 40x40 at {},{}", k % 8 * 60, k / 8 * 60), format!("<section data-frame=\"f{k}\"><h1>{n}</h1></section>"))
            })
            .unzip();
        format!("<!--\n{}\n-->\n{}", rows.join("\n"), sections.concat())
    };
    let mut store = Designs::open(&f.dir).unwrap();
    store.write("many", html(0), "claude", None).unwrap();
    view.update(cx, |v, cx| {
        v.draw = |_, _, _, _, _| {
            // Were it tried without end, this ends the test.
            assert!(TRIED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 400, "tried again and again");
            Err("Chrome made no picture".into())
        };
        v.show(v.place.clone(), Some("many".into()), cx);
    });
    let mut most = 0;
    while cx.executor().tick() {
        most = most.max(view.read_with(cx, |v, _| v.drawing));
    }
    assert_eq!(most, DRAWING);
    assert_eq!(tried(), 40);
    // An agent writes on and on: they are left alone.
    for n in 1..4 {
        store.write("many", html(n), "claude", None).unwrap();
        look(cx);
    }
    assert_eq!(tried(), 40);
    cx.executor().advance_clock(PAUSE);
    cx.run_until_parked();
    assert_eq!(tried(), 80);
    // The same version is not tried again; Draw again is a person's word.
    cx.executor().advance_clock(PAUSE * 3);
    cx.run_until_parked();
    assert_eq!(tried(), 80);
    view.update(cx, |v, cx| v.draw_again(cx));
    cx.run_until_parked();
    assert_eq!(tried(), 120);
    assert_eq!(view.read_with(cx, |v, _| v.drawing), 0);
}

#[test]
fn without_chrome_it_is_said_once_and_the_rest_works() {
    let f = fixture("chromeless", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    view.update(cx, |v, cx| {
        v.draw = |_, _, _, _, _| Err("no Chrome".into());
        v.can_draw = || false;
        v.show(v.place.clone(), Some("systems/relay".into()), cx);
    });
    cx.run_until_parked();
    view.update(cx, |v, cx| v.show(v.place.clone(), Some("phone".into()), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("designs-no-chrome").is_some() && cx.debug_bounds("designs-frame-note").is_some());
    // A frame is picked by its name, commented on and its thread read.
    click(cx, "designs-name-note");
    assert_eq!(view.read_with(cx, |v, _| v.picked_words()).as_deref(), Some("note  ›  Frame"));
    keys(cx, "c");
    click_in(cx, &view, "note", 200., 200.);
    write_text(cx, "Empty?");
    keys(cx, "enter");
    assert_eq!(Designs::open(&f.dir).unwrap().comments(None).unwrap()[0].frame, "note");
    assert!(cx.debug_bounds("designs-pin-1").is_some() && cx.debug_bounds("designs-thread").is_some());
    // Not by gpui, which can hand the address, and the key in it, to a program as an argument.
    view.update(cx, |v, _| v.in_browser = |_, slug| Err(format!("no browser for {slug}")));
    click(cx, "designs-in-browser");
    assert_eq!((view.read_with(cx, |v, _| v.notice.clone()).as_deref(), cx.opened_url()), (Some("no browser for phone"), None));
    view.update(cx, |v, _| v.in_browser = |_, _| Ok(()));
    click(cx, "designs-in-browser");
    // It opened this time; a snap browser on Linux may show nothing, so the other way is named there.
    let said = view.read_with(cx, |v, _| v.notice.clone());
    assert_eq!(said.is_some_and(|s| s.contains("mallee design open phone --no-browser")), cfg!(target_os = "linux"));
    // Installed since: seen on the next look.
    view.update(cx, |v, _| (v.draw, v.can_draw) = (drawn, || true));
    look(cx);
    assert!(cx.debug_bounds("designs-no-chrome").is_none());
    assert!(view.read_with(cx, |v, _| v.shots.values().all(|s| s.image.is_some())));
}

#[test]
fn the_canvas_keeps_its_keys_after_a_click_in_the_title_bar() {
    let f = fixture("keys", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    click(cx, "designs-more");
    assert!(cx.debug_bounds("designs-menu-Draw again").is_some());
    keys(cx, "escape");
    assert!(cx.debug_bounds("designs-menu-Draw again").is_none());
    keys(cx, "h");
    assert_eq!(view.read_with(cx, |v, _| v.tool), Tool::Pan);
}

#[test]
fn a_frame_is_drawn_on_the_canvas_named_and_added() {
    let f = fixture("frame", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    keys(cx, "f");
    let from = cx.debug_bounds("designs-frame-notes").unwrap().bottom_left() + point(px(10.), px(10.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + point(px(120.), px(80.)), Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(from + point(px(120.), px(80.)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.input.buf.text.clone()), "frame-1");
    keys(cx, "enter");
    let made = design::frames(&std::fs::read_to_string(f.dir.join("phone.mled")).unwrap()).unwrap();
    assert_eq!(made[2], Frame { name: "frame-1".into(), width: 120, height: 80, x: 10, y: 310 });
    assert!(cx.debug_bounds("designs-frame-frame-1").is_some());
}

#[test]
fn a_system_is_opened_from_the_designs_menu_and_copies_its_source() {
    let f = fixture("system", false);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    click(cx, "designs-design");
    click(cx, "designs-menu-Systems › relay");
    // Drawn for the theme's scheme, straight on the canvas: no frame names, no frame tool.
    view.read_with(cx, |v, _| assert_eq!((v.kind(), v.shots.len(), v.shots["map"].of), (Kind::System, 1, (1, true))));
    assert!(cx.debug_bounds("designs-name-map").is_none() && cx.debug_bounds("designs-Frame").is_none());
    click(cx, "designs-copy");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("graph LR; mac --> relay\n"));
    assert_eq!(notice(cx, &view), "Copied as Mermaid");
    // The other scheme is drawn when the theme changes.
    cx.update(|window, cx| {
        cx.set_global(Theme::light());
        window.refresh();
    });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.shots["map"].of), (1, false));
}

#[test]
fn who_last_edited_a_frame_opens_their_thread() {
    let f = fixture("editor", false);
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    view.update(cx, |v, cx| {
        v.editors = vec![Editor { agent: "codex".into(), thread: "2".into(), frames: vec!["note".into()], at: 0 }];
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("designs-editor-notes").is_none());
    assert_eq!(view.read_with(cx, |v, _| v.titles["2"].clone()), "Start the phone app");
    click(cx, "designs-editor-note");
    shell.read_with(cx, |s, _| assert_eq!((s.in_designs, s.thread().unwrap().head.conv.id.as_str()), (false, "2")));
}

#[test]
fn a_project_without_designs_says_so_and_is_given_no_folder() {
    let f = fixture("bare", true);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    assert!(view.read_with(cx, |v, _| v.shelf().is_some_and(|s| s.design.is_none())) && !f.dir.exists());
    // One written since is shown on the next look; a frame that cannot be drawn says why, and is not tried again and again.
    view.update(cx, |v, _| v.draw = |_, _, _, _, _| Err("no Chrome".into()));
    Designs::open(&f.dir).unwrap().write("phone", PHONE.into(), "claude", None).unwrap();
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!(v.shots["notes"].failed, Some(((1, false), "no Chrome".into()))));
    view.update(cx, |v, cx| {
        v.draw = drawn;
        v.draw_again(cx);
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.shots.values().all(|s| s.failed.is_none() && s.image.is_some())));
}

#[test]
fn a_picture_is_no_larger_than_the_screen_needs() {
    assert_eq!([0.1, 0.3, 0.8, 1.6, 5.].map(|s| level(s, 844)), [0.25, 0.5, 1., 2., 2.]);
    // Nor than a graphics card takes.
    assert_eq!([4096, 8192, 16_000].map(|side| level(5., side)), [2., 1., 0.5]);
    let png = std::env::temp_dir().join(format!("mallee-designs-level-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(80, 40, image::Rgba([10, 20, 30, 255])).save(&png).unwrap();
    let small = load(&png, 0.5).unwrap();
    assert_eq!((small.size(0).width.0, small.size(0).height.0, &small.as_bytes(0).unwrap()[..4]), (20, 10, &[30u8, 20, 10, 255][..]));
    // White beside nothing stays white where the two meet, and black stays black, whatever colour the nothing has.
    for (ink, nothing) in [(255u8, 0u8), (0, 255)] {
        let pixel = |x, _| image::Rgba(if x < 4 { [ink, ink, ink, 255] } else { [nothing, nothing, nothing, 0] });
        image::RgbaImage::from_fn(9, 1, pixel).save(&png).unwrap();
        let edge = load(&png, 1.).unwrap();
        assert!(edge.as_bytes(0).unwrap().as_chunks::<4>().0.iter().all(|p| p[3] < 8 || p[0].abs_diff(ink) < 15), "{:?}", edge.as_bytes(0));
    }
    std::fs::remove_file(png).unwrap();
}
