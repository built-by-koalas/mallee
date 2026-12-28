//! Every view drawn from 1x1 to 200x60: nothing panics, and nothing is lost off a narrow side. Every size up to
//! 110x18 and every tenth past it; with MALLEE_EVERY_SIZE=1 all 12,000 (half an hour of one core, unoptimised).

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use mallee::session::Target;
use mallee::types::{Asks, ConversationHead, Turn};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};

use super::{App, JobMenu, Overlay, review, tabs::Tab, view};

const VIEWS: &[&str] = &["home", "thread", "canvas", "question", "note beside", "files", "changes", "notes", "the thread by the files",
    "review beside", "the thread by a review", "review section", "file tab", "diff tab", "terminal beside", "terminal tab", "sidebar", "thread menu", "list options", "worktree picker", "one worktree", "agents",
    "inbox", "jobs", "leader", "prefix", "help", "palette", "timeline", "ribbon", "modes", "places", "subs", "memory", "stack", "new worktree", "split"];

/// A thread under way in a checkout with subs three deep, its names wide ones.
pub(super) fn app(view: &str) -> App {
    let (tx, rx) = mpsc::channel();
    let pane = if view == "home" { "" } else { "%1" };
    let target = Target { pane: pane.into(), agent: "codex".into(), conversation: "c1".into(), ..Default::default() };
    let root = std::env::current_dir().unwrap();
    let here = root.to_string_lossy().into_owned();
    let mut session = mallee::Session::new(root, "codex".into(), Arc::new(Mutex::new(target)), tx, rx);
    session.tx = mpsc::channel().0;
    session.mode = "plan".into();
    session.branch = "fix/空の検索-returns-nothing".into();
    session.heads = vec![ConversationHead { id: "c1".into(), agent: "codex".into(), cwd: here, asked: "空の検索 returns 🐨 everything".into(), ..Default::default() }];
    let turn = |n, kind: &str, text: &str| (n, Box::new(Turn { n, kind: kind.into(), text: text.into(), ..Default::default() }));
    session.live.extend([turn(1, "asked", "make an empty search return nothing, and test it"),
        turn(2, "said", "Done. 空の検索 now:\n\n- trims `query`\n\n```js\nif (!q) return [];\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |")]);
    let tab = |pane: &str, name: &str, state| mallee::sub::Tab { pane: pane.into(), name: name.into(), agent: "codex".into(), state, question: None, task: "Look".into(), place: "@fedora".into(), pid: 0, children: vec![], doing: String::new(), said: String::new(), model: String::new(), from: String::new(), thread: String::new() };
    if view == "agents" || view == "subs" { session.tabs = vec![tab("%1", "codex", ""), tab("%2", "見直し-review-🐨", "working"), tab("%3", "docs", "asks")]; }
    let mut app = App::new(session, Default::default(), Default::default(), Default::default(), mpsc::sync_channel(1).0, mpsc::channel().0);
    app.sidebar.nested(&["%1", "%2", "%3", "%4", "%5"]);
    app.place = "~/code/shop".into();
    app
}

fn a_review(slug: &str) -> review::Review {
    let mut r = review::Review::kept(std::env::current_dir().unwrap(), slug);
    r.label = "空の検索 review".into();
    r.files = ["src/search.rs", "src/ui/b.rs", "README.md"].map(|p| review::File { path: p.into(), added: 12, removed: 3, status: "M".into(), threads: 1, ..Default::default() }).to_vec();
    r.rows = (1..80).map(|n| review::Row { kind: ["context", "add", "del"][n as usize % 3].into(), old: Some(n), new: Some(n), text: "    let 空 = search(query);".into(), ..Default::default() }).collect();
    r.path = vec![review::Stop { file: "src/search.rs".into(), line: 4, part: "search".into(), why: "changes search".into(), ..Default::default() }; 3];
    r
}

fn show(app: &mut App, view: &str) {
    let key = |app: &mut App, c| { app.right_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)); };
    match view {
        "canvas" => app.layout.mode = crate::tui::Mode::Canvas,
        "question" => app.session.state.asks = Some(Asks { text: "Which cases?".into(), options: vec!["Blank".into(), "All".into()], ..Default::default() }),
        "note beside" => app.note_open = Some("gone.md".into()),
        "files" | "changes" | "notes" | "the thread by the files" => {
            app.toggle_right();
            key(app, match view { "changes" => '2', "notes" => '4', _ => '1' });
            app.on_agent = view.starts_with("the thread");
        }
        "review beside" | "the thread by a review" => {
            app.review = Some(a_review("worktree"));
            app.review.as_mut().unwrap().stop = Some(0);
            app.on_agent = view.starts_with("the thread");
        }
        "review section" => { app.toggle_right(); key(app, '3'); app.review = Some(a_review("worktree")); }
        "file tab" | "diff tab" => {
            let path = "src/search.rs".to_string();
            app.tabs.strip.open.push(if view == "file tab" { Tab::File(path) } else { Tab::Diff { path, slug: "worktree".into() } });
            app.tabs.strip.active = 1;
            let mut r = a_review("worktree");
            (r.browse, r.filtering) = (view == "file tab", view == "diff tab");
            app.review = Some(r);
        }
        "terminal beside" => app.tabs.strip.split = Some(Tab::Preview("http://localhost:5173".into())),
        "terminal tab" => { app.tabs.strip.open.push(Tab::Preview("http://localhost:5173".into())); app.tabs.strip.active = 1; }
        "sidebar" => app.focus_left(),
        "thread menu" => {
            app.focus_left();
            app.open_menu(crate::sidebar::Item::Agent("%2".into()));
            app.menu_key(KeyCode::Char('c').into());
        }
        "list options" => { app.focus_left(); app.open_menu(crate::sidebar::Item::Projects); }
        "worktree picker" | "one worktree" => {
            let here = app.checkout().to_string_lossy().into_owned();
            let tree = |n: usize| mallee::places::Worktree { name: format!("修正-tree-{n}"), path: if n == 0 { here.clone() } else { format!("{here}.{n}") },
                branch: "fix/空の検索-returns-nothing".into(), main: n == 0, ..Default::default() };
            app.world = Some(super::PlaceState { worktrees: (0..9).map(tree).collect(), ..Default::default() });
            app.focus_left();
            if view == "one worktree" { app.focus_tree(); } else {
                app.open_picker(None);
                app.menu_key(KeyCode::Down.into());
                app.menu_key(KeyCode::Char('.').into());
            }
        }
        "agents" => app.agents_open = Some(true),
        "inbox" => app.dash = true,
        "jobs" => app.jobs = Some(JobMenu { rows: vec![], selected: 0, updated: Some((0, Instant::now())) }),
        "leader" => app.leader = true,
        "prefix" => app.prefix = true,
        "help" => app.help = Some(super::Help::default()),
        "palette" => app.overlay = Overlay::Palette,
        "timeline" => app.overlay = Overlay::Timeline,
        "ribbon" => app.overlay = Overlay::Ribbon,
        "modes" => app.open_modes(),
        "places" => app.overlay = Overlay::Places,
        "subs" => app.overlay = Overlay::Subs,
        "memory" => app.overlay = Overlay::Memory,
        "stack" => app.overlay = Overlay::Stack,
        "new worktree" => {
            (app.new_wt.from, app.new_wt.on, app.new_wt.with) = (vec!["main".into()], vec!["this computer".into(), "fedora".into()], vec!["codex".into()]);
            app.overlay = Overlay::NewWorktree;
        }
        "split" => app.overlay = Overlay::Split(true),
        _ => {}
    }
}

/// One view at every size: the first size it fails at and how many do.
fn sweep(name: &str) -> Option<String> {
    let mut app = app(name);
    show(&mut app, name);
    let until = Instant::now() + Duration::from_secs(5);
    while app.right.as_ref().is_some_and(|p| p.reading()) && Instant::now() < until { std::thread::sleep(Duration::from_millis(5)); app.poll_right(); }
    let all = std::env::var_os("MALLEE_EVERY_SIZE").is_some();
    let sizes = (1..=200).flat_map(|w| (1..=60).map(move |h| (w, h))).filter(|(w, h)| all || (*w <= 110 || w % 10 == 0) && (*h <= 18 || h % 10 == 0));
    let failed: Vec<_> = sizes.filter(|&(w, h)| {
        app.cols = w;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            // the frame alone: comparing it with the one before would take most of the time
            let mut f = terminal.get_frame();
            view::draw(&mut app, &mut f);
            if app.prefix || app.leader || app.jobs.is_some() { view::workspace_popup(&app, &mut f); }
            if let Some(help) = &mut app.help { view::help(help, &app.keys, app.layout.vim_keys, &mut f); }
            // the right sidebar covers a screen under 100 columns; from there the thread beside it is whole, its last sign at the margin
            if name == "files" && w >= 40 && h >= 16 {
                let (x, sign) = if w < 100 { (2, "F") } else { (w - (w / 3).max(32) - 3, "◨") };
                assert_eq!(f.buffer_mut()[(x, 0)].symbol(), sign);
            }
        })).is_err()
    }).collect();
    failed.first().map(|(w, h)| format!("{name}: {} sizes, the first {w}x{h}", failed.len()))
}

#[test]
fn every_view_draws_at_every_size() {
    super::plan_comments::alone("sizes::every_view_draws_at_every_size", || {
        let next = Mutex::new(VIEWS.iter());
        let failed = Mutex::new(vec![]);
        std::thread::scope(|s| for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| while let Some(name) = { let n = next.lock().unwrap().next(); n } {
                let bad = sweep(name);
                failed.lock().unwrap().extend(bad);
            });
        });
        let failed = failed.into_inner().unwrap();
        assert!(failed.is_empty(), "{failed:#?}");
    });
}

/// ⌃Z's numbers are for a person's buttons, no key of theirs can be one; the buttons past the ninth are in ⌃K.
#[test]
fn numbers_are_the_buttons_and_every_button_is_in_the_palette() {
    super::plan_comments::alone("sizes::numbers_are_the_buttons_and_every_button_is_in_the_palette", || {
        assert!(!crate::keys::Keys::from("[workspace]\nsidebar = '3'\n").1.is_empty());
        let mut home = app("home");
        let mut app = app("thread");
        let buttons: String = (1..=12).map(|n| format!("[[buttons]]\nlabel = 'Mine {n}'\naction = 'tools'\n")).collect();
        app.layout = crate::tui::parse(&buttons).unwrap();
        home.layout = app.layout.clone();
        assert!(home.session.home());
        for app in [&home, &app] {
            assert_eq!(app.palette().into_iter().filter(|g| matches!(g, super::Go::Button(l, _) if l.starts_with("Mine"))).count(), 12);
        }
        app.input.set("terminal split");
        assert!(app.palette().iter().any(|g| matches!(g, super::Go::Do(n, _) if *n == super::SPLIT_TERMINAL)));
    });
}

fn wheel(app: &mut App, column: u16, row: u16) {
    use ratatui::crossterm::event::{MouseEvent, MouseEventKind};
    app.mouse(MouseEvent { kind: MouseEventKind::ScrollUp, column, row, modifiers: KeyModifiers::NONE });
}

fn drawn(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
    app.cols = w;
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| view::draw(app, f)).unwrap();
    terminal.backend().buffer().clone()
}

fn what(app: &App, x: u16, y: u16) -> Option<super::Hit> {
    app.hits.borrow().iter().rev().find(|(r, _)| r.contains((x, y).into())).map(|(_, h)| *h)
}

#[test]
fn protocol_modes_are_the_ones_this_thread_can_take() {
    super::plan_comments::alone("sizes::protocol_modes_are_the_ones_this_thread_can_take", || {
        let mut app = app("thread");
        let menu = |app: &mut App, height| drawn(app, 112, height).content.iter().map(|c| c.symbol()).collect::<String>();
        app.open_modes();
        assert!(menu(&mut app, 32).contains("› plan"));
        let pane = "w-shop01";
        let dir = mallee::wired::dir(pane);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("wire"), "codex").unwrap();
        std::fs::write(dir.join("mode"), "ask").unwrap();
        std::fs::write(dir.join("out.jsonl"), "{\"id\":\"models-1\",\"result\":{\"data\":[]}}\n").unwrap();
        app.session.target.lock().unwrap().pane = pane.into();
        app.open_modes();
        for h in [32, 10] {
            let shown = menu(&mut app, h);
            assert!(shown.contains("› ask") && shown.contains("auto") && !shown.contains("reads and plans"), "{shown}");
        }
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.overlay_key(key(KeyCode::Down));
        assert!(menu(&mut app, 32).contains("› plan"));
        app.overlay_key(key(KeyCode::Down));
        app.overlay_key(key(KeyCode::Enter));
        assert_eq!(std::fs::read_to_string(dir.join("mode")).unwrap(), "auto");
        app.open_modes();
        assert!(menu(&mut app, 32).contains("› auto"));
        app.overlay_key(key(KeyCode::Esc));
        app.input.set("/plan");
        assert!(app.menu().iter().any(|row| row.insert == "/plan"));
        app.key(key(KeyCode::Enter));
        assert_eq!(std::fs::read_to_string(dir.join("mode")).unwrap(), "plan");
        assert_eq!(std::fs::read_to_string(dir.join("in.jsonl")).unwrap(), "");
    });
}

#[test]
fn protocol_modes_never_take_a_label_in_place_of_a_withdrawn_id() {
    super::plan_comments::alone("sizes::protocol_modes_never_take_a_label_in_place_of_a_withdrawn_id", || {
        let mut app = app("thread");
        app.session.agent = "grok".into();
        let pane = "w-shop02";
        app.session.target.lock().unwrap().pane = pane.into();
        let dir = mallee::wired::dir(pane);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("wire"), "acp").unwrap();
        std::fs::write(dir.join("session"), "shop").unwrap();
        let offer = |ids: &[&str]| {
            let modes: Vec<_> = ids.iter().map(|id| serde_json::json!({"id": id, "name": "plan"})).collect();
            let state = serde_json::json!({"modes": {"currentModeId": "plan", "availableModes": modes}});
            std::fs::write(dir.join("session.json"), state.to_string()).unwrap();
        };
        offer(&["auto", "plan"]);
        app.input.set("/plan");
        assert!(app.menu().iter().any(|row| row.insert == "/plan"));
        app.open_modes();
        offer(&["auto", "auto\nplan"]);
        app.overlay_key(KeyCode::Enter.into());
        assert!(app.session.note.contains("no mode plan"), "{}", app.session.note);
        assert!(!dir.join("in.jsonl").exists());
        assert!(!app.menu().iter().any(|row| row.label == "/plan"));
        app.key(KeyCode::Enter.into());
        assert!(app.session.note.contains("no plan mode"), "{}", app.session.note);
        app.session.note.clear();
        app.session.send("/plan");
        assert!(app.session.note.contains("no plan mode"));
        assert!(!dir.join("in.jsonl").exists());
        app.open_modes();
        assert_eq!(app.modes.rows, [("auto".to_string(), String::new())]);
        app.session.target.lock().unwrap().pane = "w-shop03".into();
        app.overlay_key(KeyCode::Enter.into());
        assert!(app.session.note.contains("thread changed"));
        app.open_modes();
        assert_eq!(app.overlay, Overlay::None);
    });
}

#[test]
fn a_limit_is_said_by_the_card_also_while_something_runs_in_the_background() {
    for (says, background, note) in [("limit reached: goes on 16:59", 1, ""), ("limit reached, end not known", 0, "Copied"), (mallee::acts::OVER, 0, "one\ntwo")] {
        let mut app = app("thread");
        let epoch = app.session.target().epoch;
        app.session.take(mallee::session::Msg::Refused(epoch, Some((9, says.into()))));
        app.session.state.background = background;
        app.session.note = note.into();
        let screen = drawn(&mut app, 120, 30);
        let lines: Vec<String> = (0..30).map(|y| (0..120).map(|x| screen[(x, y)].symbol()).collect()).collect();
        assert!(lines.iter().skip(1).any(|l| l.contains(says) && (background == 0 || l.contains("1 still running"))), "{lines:#?}");
    }
}

/// The wheel over the thread the sidebar covers moves nothing; a click anywhere beside the sidebar goes back.
#[test]
fn two_texts_never_share_a_place_on_the_top_line() {
    let mut told = false;
    for w in 60..=160 {
        // koala's home: how the turn went, or the folder's end where both don't fit
        let mut app = app("thread");
        // A long worktree name can hide the folder label even at 160 columns.
        app.session.root = "/tmp/koala".into();
        app.opened_in = Some("/tmp/garden".into());
        app.session.done = Some((Instant::now(), 1));
        app.session.done_quiet = false;
        app.wave = None;
        app.session.branch.clear();
        app.session.heads[0].asked = "hi".into();
        for t in app.session.live.values_mut() { t.text = "hi".into(); }
        let screen = drawn(&mut app, w, 30);
        let line: String = (0..w).map(|x| screen[(x, 0)].symbol()).collect();
        if let Some((_, after)) = line.split_once("koala in ") { assert!(!after.contains('●'), "{w}: {line}"); }
        if let Some((_, after)) = line.split_once("● done in 1s") { assert!(after.starts_with(' ') && line.contains("koala in "), "{w}: {line}"); }
        told |= line.contains("● done in 1s");
        // a review: where one is in it, and how far through
        let mut app = self::app("diff tab");
        show(&mut app, "diff tab");
        app.review.as_mut().unwrap().stop = Some(0);
        let screen = drawn(&mut app, w, 30);
        let lines: Vec<String> = (0..30).map(|y| (0..w).map(|x| screen[(x, y)].symbol()).collect()).collect();
        if let Some(line) = lines.iter().find(|l| l.contains("stop 1 of 3")) { assert!(line.contains("  stop 1 of 3"), "{w}: {line}"); }
    }
    assert!(told, "it is said where there is room");
}

#[test]
fn nothing_under_the_sidebar_is_reached() {
    super::plan_comments::alone("sizes::nothing_under_the_sidebar_is_reached", || {
        let mut long = app("sidebar");
        (long.shown, long.reading) = ((0..200).map(|n| format!("line {n}").into()).collect(), 80);
        drawn(&mut long, 80, 24);
        wheel(&mut long, 60, 10);
        assert!(long.scroll > 0, "the thread itself scrolls");
        long.scroll = 0;
        long.focus_left();
        drawn(&mut long, 80, 24);
        assert!(view::left_over(&long, 80));
        for x in [32, 60, 79] { wheel(&mut long, x, 10); }
        assert_eq!(long.scroll, 0);

        // At the right, with the agents' panel open past it.
        let mut app = app("agents");
        (app.agents_open, app.layout.sidebar) = (Some(true), crate::tui::Side::Right);
        app.focus_left();
        let width = (100..140).find(|&w| { app.cols = w; view::left_over(&app, w) && view::side_open(&app, w) }).expect("both at one width");
        drawn(&mut app, width, 30);
        let from = width - view::side_w(&app) - view::LEFT_OVER;
        for x in 0..width {
            let back = matches!(what(&app, x, 15), Some(super::Hit::SideKey(KeyCode::Esc)));
            assert_eq!(back, !(from..from + view::LEFT_OVER).contains(&x), "column {x} of {width}, the sidebar from {from}");
        }
    });
}

/// The arrow folds a sub however deep it hangs, and its logo opens it.
#[test]
fn a_click_on_the_arrow_folds_at_every_depth() {
    super::plan_comments::alone("sizes::a_click_on_the_arrow_folds_at_every_depth", || {
        let mut app = app("sidebar");
        app.sidebar.nested(&["%1", "%2", "%3", "%4", "%5", "%6", "%7"]);
        app.focus_left();
        let screen = drawn(&mut app, 160, 40);
        let mut depths = 0;
        for y in 0..40 {
            let Some(x) = (0..31).find(|&x| screen[(x, y)].symbol() == "▾") else { continue };
            let Some(super::Hit::Left(i)) = what(&app, x, y) else { continue };
            if !matches!(app.sidebar_row(i), Some(crate::sidebar::Item::Agent(_) | crate::sidebar::Item::Thread { .. })) { continue; }
            depths += 1;
            app.click_left(i, x, 32);
            assert_eq!(drawn(&mut app, 160, 40)[(x, y)].symbol(), "▸", "row {y}, the arrow at {x}");
            app.click_left(i, x, 32);
            drawn(&mut app, 160, 40);
        }
        assert!(depths >= 5, "{depths} arrows");
    });
}

/// A menu is as wide as its words are drawn, and a submenu without room beside it takes its place. A screen too
/// small for a menu (under 8 columns or 7 rows) shows only the way back, so none is drawn at width 1.
#[test]
fn menus_fit_wide_names_and_narrow_screens() {
    super::plan_comments::alone("sizes::menus_fit_wide_names_and_narrow_screens", || {
        let dir = std::path::PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap()).join("mallee");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("sections"), "c1\t検索の空の結果を直す\n").unwrap();
        let mut app = app("sidebar");
        app.sidebar.nested(&[]);
        app.sidebar.marks = crate::sidebar::Marks::read();
        app.focus_left();
        let path = app.session.heads[0].cwd.clone();
        app.open_menu(crate::sidebar::Item::Thread { id: "c1".into(), path });
        app.menu_key(KeyCode::Char('s').into());
        let text = |b: &ratatui::buffer::Buffer, w: u16, y: u16| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>().replace(' ', "");
        let wide = drawn(&mut app, 160, 30);
        let all: Vec<_> = (0..30).map(|y| text(&wide, 160, y)).collect();
        assert!(all.iter().any(|l| l.contains("✓検索の空の結果を直す│")), "the whole name, then the border: {all:#?}");
        assert!(all.iter().any(|l| l.contains("Rename…r│")), "{all:#?}");
        let subs = |app: &App| app.hits.borrow().iter().filter(|(_, h)| matches!(h, super::Hit::SideMenu(true, _))).count();
        let mains = |app: &App| app.hits.borrow().iter().filter(|(_, h)| matches!(h, super::Hit::SideMenu(false, _))).count();
        assert!(subs(&app) == 3 && mains(&app) == 8, "both, whole: {} {}", subs(&app), mains(&app));
        let narrow = drawn(&mut app, 40, 30);
        assert!(subs(&app) == 3 && mains(&app) == 0, "the submenu alone");
        assert_eq!((0..30).filter(|&y| text(&narrow, 40, y).contains('╭')).count(), 1);
        for (w, h) in [(1, 30), (7, 30), (40, 6)] {
            drawn(&mut app, w, h);
            assert_eq!(subs(&app) + mains(&app), 0, "{w}x{h}");
        }
    });
}

/// 70 worktrees: the picker says how many more, and keeps its head and foot while they scroll.
#[test]
fn seventy_worktrees_scroll_under_the_pickers_head_and_over_its_foot() {
    super::plan_comments::alone("sizes::seventy_worktrees_scroll_under_the_pickers_head_and_over_its_foot", || {
        let mut app = app("sidebar");
        let here = app.checkout().to_string_lossy().into_owned();
        let tree = |n: usize| mallee::places::Worktree { name: format!("tree-{n:02}"), path: if n == 0 { here.clone() } else { format!("{here}.{n}") },
            branch: format!("fix/{n:02}"), main: n == 0, ..Default::default() };
        // Opened in a linked worktree before they were read: the project is the main one's once they are.
        app.focus_left();
        app.open_picker(None);
        let mut trees: Vec<_> = (0..70).map(tree).collect();
        trees[0].main = false;
        trees[1].main = true;
        app.world = Some(super::PlaceState { worktrees: trees, ..Default::default() });
        app.places_read();
        let screen = |app: &mut App| {
            let b = drawn(app, 160, 30);
            (0..30).map(|y| (0..160).map(|x| b[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
        };
        let first = screen(&mut app);
        assert!(first.contains(" more  ›") && first.contains("+ New worktree…"), "{first}");
        for c in "fix/6".chars() { app.menu_key(KeyCode::Char(c).into()); }
        let found = screen(&mut app);
        assert!(found.contains("tree-69") && !found.contains("tree-59"), "{found}");
        for _ in 0..5 { app.menu_key(KeyCode::Backspace.into()); }
        // "more" is the last but one of its rows.
        screen(&mut app);
        let rows = app.hits.borrow().iter().filter(|(_, h)| matches!(h, super::Hit::SideMenu(false, _))).count();
        for _ in 0..rows - 2 { app.menu_key(KeyCode::Down.into()); }
        app.menu_key(KeyCode::Enter.into());
        assert!(!screen(&mut app).contains(" more  ›"));
        for _ in 0..80 { app.menu_key(KeyCode::Down.into()); drawn(&mut app, 160, 30); }
        let last = screen(&mut app);
        assert!(last.contains("+ New worktree…") && last.contains("Show one worktree") && !last.contains("tree-05"), "{last}");
    });
}

#[test]
fn the_worktree_picker_covers_the_thread() {
    super::plan_comments::alone("sizes::the_worktree_picker_covers_the_thread", || {
        let mut app = app("worktree picker");
        app.cols = 160;
        app.focus_left();
        assert!(!view::covered(&app, 160));
        show(&mut app, "worktree picker");
        assert!(view::covered(&app, 160));
    });
}

/// `theme light` as the frame is drawn: every cell with a word or a line reads, and `theme dark` changes none.
#[test]
fn light_reads_in_every_cell_drawn_and_dark_is_as_it_was() {
    crate::plan_comments::alone("sizes::light_reads_in_every_cell_drawn_and_dark_is_as_it_was", || {
        for name in ["home", "question", "inbox", "review beside", "diff tab", "sidebar", "help", "palette"] {
            let mut app = app(name);
            show(&mut app, name);
            app.cols = 120;
            let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
            terminal.draw(|f| super::view::draw(&mut app, f)).unwrap();
            let mut drawn = terminal.backend().buffer().clone();
            // (the ground main.rs paints behind `background black`)
            for cell in &mut drawn.content { if cell.bg == ratatui::style::Color::Reset { cell.set_bg(ratatui::style::Color::Black); } }
            let mut after = drawn.clone();
            super::view::lit(&mut after);
            let mut plain = drawn.clone();
            for cell in &mut plain.content { if cell.underline_color == super::view::PICTURE { cell.underline_color = ratatui::style::Color::Reset; } }
            assert_eq!(after, plain, "{name}: dark");
            super::view::use_theme(crate::tui::Theme::Light);
            // (from the frame as drawn: the marks are still on it)
            after = drawn.clone();
            super::view::lit(&mut after);
            super::view::use_theme(crate::tui::Theme::Dark);
            for (at, cell) in after.content.iter().enumerate() {
                if cell.symbol().trim().is_empty() || cell.symbol().starts_with('\u{10EEEE}') || drawn.content[at].underline_color == super::view::PICTURE { continue; }
                let [fg, bg] = [cell.fg, cell.bg].map(|c| super::view::channels(c).unwrap());
                assert!(super::view::contrast(fg, bg) >= 4.5, "{name} {},{} {:?}: {:?} on {:?}", at % 120, at / 120, cell.symbol(), cell.fg, cell.bg);
            }
        }
    });
}
