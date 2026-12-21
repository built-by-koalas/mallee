//! Run from a repository with `cargo run --manifest-path <mallee>/desktop/Cargo.toml`.
//! A debug build with `--features proof` saves the first loaded frame to `MALLEE_DESKTOP_SHOT`
//! and quits. For that frame only, `MALLEE_DESKTOP_THEME` can be `light` or `dark`.
use gpui::{
    App, Bounds, Context, KeyBinding, QuitMode, TitlebarOptions, Window, WindowAppearance,
    WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size,
};
use mallee::{alone, places::Worktree};
use std::collections::HashSet;

use catalog::{Catalog, Project, Thread};
use theme::Theme;

macro_rules! icon {
    ($name:literal, $color:expr) => {
        gpui::svg()
            .data(include_bytes!(concat!("../icons/", $name, ".svg")))
            .size(px(15.))
            .flex_none()
            .text_color($color)
    };
}

mod bars;
mod catalog;
mod sidebar;
pub mod theme;

actions!(desktop, [Next, Previous, Close, Quit]);

#[derive(Default)]
struct Shell {
    data: Option<Catalog>,
    project: usize,
    selected: Option<String>,
    tree: Option<Worktree>,
    tree_read: Option<gpui::Task<()>>,
    folded: HashSet<String>,
    earlier: bool,
    hidden: bool,
}

impl Shell {
    fn new(cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        let (send, updates) = async_channel::bounded(1);
        cx.background_executor()
            .spawn(async move {
                Catalog::read(&cwd, |data| send.send_blocking(data).is_ok());
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(data) = updates.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        let root = shell.project().map(|p| p.root.as_str());
                        shell.project = data
                            .projects
                            .iter()
                            .position(|p| Some(p.root.as_str()) == root)
                            .unwrap_or(0);
                        shell.data = Some(data);
                        if shell.thread().is_none() {
                            shell.select_first();
                        }
                        shell.read_trees(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self::default()
    }

    fn project(&self) -> Option<&Project> {
        self.data.as_ref()?.projects.get(self.project)
    }

    fn thread(&self) -> Option<&Thread> {
        let key = self.selected.as_deref()?;
        let data = self.data.as_ref()?;
        data.koala.find(key).or_else(|| {
            self.project()?
                .threads
                .iter()
                .find_map(|thread| thread.find(key))
        })
    }

    fn select_first(&mut self) {
        self.selected = self
            .project()
            .and_then(|p| p.threads.first())
            .map(|t| t.key().into());
    }

    fn checkout_project(&self) -> usize {
        self.thread()
            .and_then(|t| t.project)
            .unwrap_or(self.project)
    }

    fn status_project(&self) -> Option<&Project> {
        self.data.as_ref()?.projects.get(self.checkout_project())
    }

    fn select(&mut self, key: String, cx: &mut Context<Self>) {
        self.selected = Some(key);
        self.read_trees(cx);
        cx.notify();
    }

    fn checkout(&self) -> Option<(&str, &str)> {
        let root = self.status_project()?.root.as_str();
        let cwd = match self.thread() {
            Some(t) if t.remote.is_some() || t.project.is_none() => return None,
            Some(t) => t.head.cwd.as_str(),
            None => root,
        };
        Some((root, cwd))
    }

    fn read_trees(&mut self, cx: &mut Context<Self>) {
        let Some((root, cwd)) = self.checkout().map(|(r, c)| (r.to_owned(), c.to_owned())) else {
            self.tree_read = None;
            self.set_tree(None, cx);
            return;
        };
        if self.tree.as_ref().is_some_and(|tree| tree.path != cwd) {
            self.tree = None;
        }
        let read = cx.background_executor().spawn(async move {
            let tree = alone::checkout_status(&root, &cwd);
            (root, cwd, tree)
        });
        self.tree_read = Some(cx.spawn(async move |this, cx| {
            let (root, cwd, tree) = read.await;
            this.update(cx, |shell, cx| {
                if shell.checkout() == Some((&root, &cwd)) {
                    shell.set_tree(tree, cx);
                }
            })
            .ok();
        }));
    }

    fn set_tree(&mut self, tree: Option<Worktree>, cx: &mut Context<Self>) {
        self.tree = tree;
        #[cfg(all(debug_assertions, feature = "proof"))]
        if let Some(path) = std::env::var_os("MALLEE_DESKTOP_SHOT") {
            cx.defer(move |cx| {
                let Some(window) = cx.windows().first().copied() else {
                    return;
                };
                window
                    .update(cx, |_, window, cx| {
                        window.draw(cx).clear(cx);
                        window
                            .render_to_image()
                            .expect("render shell")
                            .save(path)
                            .expect("save screenshot");
                        cx.quit();
                    })
                    .expect("open window");
            });
        }
        cx.notify();
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .size_full()
            .flex()
            .bg(theme.bg)
            .text_color(theme.t1)
            .text_size(px(13.5))
            .line_height(px(18.))
            .on_action(cx.listener(|_, _: &Next, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &Previous, window, cx| window.focus_prev(cx)))
            .when(!self.hidden, |root| root.child(self.sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.title_bar(cx))
                    .child(div().flex_1().min_h_0())
                    .child(self.status_bar(theme)),
            )
    }
}

fn appearance(window: &mut Window, cx: &mut App) {
    #[cfg(all(debug_assertions, feature = "proof"))]
    if std::env::var_os("MALLEE_DESKTOP_SHOT").is_some() {
        match std::env::var("MALLEE_DESKTOP_THEME").as_deref() {
            Ok("dark") => return cx.set_global(Theme::dark()),
            Ok("light") => return cx.set_global(Theme::light()),
            _ => {}
        }
    }
    cx.set_global(match window.appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme::dark(),
        WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::light(),
    });
    window.refresh();
}

fn main() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            cx.bind_keys([
                KeyBinding::new("tab", Next, None),
                KeyBinding::new("shift-tab", Previous, None),
                KeyBinding::new("cmd-w", Close, None),
                KeyBinding::new("cmd-q", Quit, None),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(|_: &Close, cx| {
                if let Some(window) = cx.active_window() {
                    window
                        .update(cx, |_, window, _| window.remove_window())
                        .ok();
                }
            });
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(640.), px(400.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Mallee".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(16.), px(12.))),
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    appearance(window, cx);
                    window.observe_window_appearance(appearance).detach();
                    cx.new(Shell::new)
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

#[cfg(test)]
#[test]
fn sidebar_clicks_select_fold_and_restore() {
    use catalog::{Day, State};
    use mallee::types::ConversationHead;

    let thread = |name: &str, subs| Thread {
        head: ConversationHead {
            id: name.into(),
            asked: name.into(),
            agent: "codex".into(),
            ..Default::default()
        },
        state: State::Idle,
        project: None,
        remote: None,
        day: Day::Today,
        subs,
    };
    let project = Project {
        root: "/dev/null/mallee".into(),
        threads: vec![
            thread("parent", vec![thread("sub", vec![])]),
            thread("another", vec![]),
            Thread {
                day: Day::Earlier,
                ..thread("old", vec![])
            },
            Thread {
                day: Day::Earlier,
                state: State::Waiting,
                ..thread("still waiting", vec![])
            },
        ],
    };
    let other = Project {
        root: "/dev/null/other".into(),
        threads: vec![thread("other thread", vec![])],
    };
    let helper = Thread {
        project: Some(0),
        ..thread("helper", vec![])
    };
    let mut cx = gpui::TestAppContext::single();
    cx.set_global(Theme::dark());
    let (view, cx) = cx.add_window_view(|_, _| Shell {
        data: Some(Catalog {
            projects: vec![project, other],
            koala: thread("koala", vec![helper]),
            waiting: false,
        }),
        ..Default::default()
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    let click = |cx: &mut gpui::VisualTestContext, x, y| {
        cx.simulate_click(point(px(x), px(y)), Default::default());
        cx.run_until_parked();
    };
    let selected = |cx: &mut gpui::VisualTestContext, title: &str| {
        view.read_with(cx, |s, _| assert_eq!(s.thread().unwrap().title(), title));
    };
    // Folding a selected sub returns to the parent. Folding a sibling leaves selection alone.
    click(cx, 80., 377.);
    selected(cx, "sub");
    click(cx, 22., 349.);
    selected(cx, "parent");
    click(cx, 80., 377.);
    click(cx, 22., 349.);
    click(cx, 22., 349.);
    view.read_with(cx, |s, _| {
        assert!(s.folded.contains("parent"));
        assert_eq!(s.thread().unwrap().key(), "another");
    });
    click(cx, 85., 405.);
    selected(cx, "still waiting");
    click(cx, 85., 433.);
    assert!(view.read_with(cx, |s, _| s.earlier));
    click(cx, 85., 461.);
    selected(cx, "old");
    click(cx, 65., 252.);
    view.read_with(cx, |s, _| {
        assert!(!s.earlier);
        assert_eq!(s.thread().unwrap().title(), "other thread");
    });
    // Koala's helper works in the first project while the sidebar browses the second.
    click(cx, 80., 148.);
    view.read_with(cx, |s, _| {
        assert_eq!(s.project().unwrap().name(), "other");
        assert_eq!(s.status_project().unwrap().name(), "mallee");
    });
    click(cx, 95., 19.);
    assert!(view.read_with(cx, |s, _| s.hidden));
    click(cx, 95., 19.);
    assert!(!view.read_with(cx, |s, _| s.hidden));
}
