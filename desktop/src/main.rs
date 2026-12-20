//! Run from a repository with `cargo run --manifest-path <mallee>/desktop/Cargo.toml`.
use gpui::{
    App, Bounds, Context, KeyBinding, QuitMode, TitlebarOptions, Window, WindowAppearance,
    WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size,
};
use mallee::{alone, places::Worktree};
use std::{collections::HashSet, time::Duration};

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
    trees: Vec<Worktree>,
    tree_read: Option<gpui::Task<()>>,
    folded: HashSet<String>,
    earlier: bool,
    hidden: bool,
}

impl Shell {
    fn new(cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            loop {
                let dir = cwd.clone();
                let data = cx
                    .background_executor()
                    .spawn(async move { Catalog::read(&dir) })
                    .await;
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
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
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
        let old = self.checkout_project();
        self.selected = Some(key);
        if self.checkout_project() != old {
            self.trees.clear();
            self.read_trees(cx);
        }
        cx.notify();
    }

    fn read_trees(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.status_project() else {
            return;
        };
        let root = project.root.clone();
        let read = cx
            .background_executor()
            .spawn(async move { alone::worktrees(&root) });
        // Replacing the task cancels delivery for the previously selected project.
        self.tree_read = Some(cx.spawn(async move |this, cx| {
            let trees = read.await;
            this.update(cx, |shell, cx| {
                shell.trees = trees;
                cx.notify();
            })
            .ok();
        }));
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
