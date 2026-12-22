//! Run from a repository with `cargo run --manifest-path <mallee>/desktop/Cargo.toml`.
//! A debug build with `--features proof` saves the first loaded frame to `MALLEE_DESKTOP_SHOT`
//! and quits. Use `MALLEE_DESKTOP_THEME` (light or dark) and `MALLEE_DESKTOP_THREAD`
//! (a full sidebar thread id or koala) to choose the frame. `MALLEE_DESKTOP_AT`
//! optionally scrolls to a zero-based block index instead of the end. `MALLEE_DESKTOP_PANEL`
//! (Files, Changes, Review or Notes) opens the right sidebar on that section. `MALLEE_DESKTOP_PALETTE`
//! opens ⌘K and types its value. `MALLEE_DESKTOP_OPEN=review` walks the checkout's review (see `proof_review`);
//! `=notes` walks the project's notes (see `proof_notes`).
//! `MALLEE_DESKTOP_FACTORY` walks the factory's pages (see `proof_factory`).
//! `=designs` opens the project's designs (see `proof_designs`).
//! `MALLEE_DESKTOP_RELAY` walks the relay's pages (see `proof_relay`).
//! `MALLEE_DESKTOP_INBOX=1` opens the Inbox (see `proof_inbox`).
//! `MALLEE_DESKTOP_SIDEBAR` (sections, options, ungrouped or record) opens the sidebar's menus (see `proof_sidebar`).
//! `MALLEE_DESKTOP_MACHINES` opens the Machines page (see `proof_machines`).
use gpui::{
    App, Bounds, Context, KeyBinding, QuitMode, TitlebarOptions, Window, WindowAppearance,
    WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size,
};
use mallee::{alone, places::Worktree};
use std::collections::{HashMap, HashSet};

use catalog::{Catalog, Project, State, Thread, ThreadKey};
use settings::{Look, Prefs, Settings};
use theme::Theme;
use thread::ThreadView;

macro_rules! icon {
    ($name:literal, $color:expr) => {
        gpui::svg()
            .data(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/icons/",
                $name,
                ".svg"
            )))
            .size(px(15.))
            .flex_none()
            .text_color($color)
    };
}

mod bars;
mod catalog;
mod compose;
mod designs;
mod factory;
mod icons;
mod inbox;
mod machines;
mod palette;
mod preview;
mod panel;
mod plan;
mod jobs;
mod new_thread;
mod notify;
mod notes;
mod relay;
mod restart;
mod review;
mod settings;
mod terminal;
mod sidebar;
mod tabs;
pub mod theme;
mod thread;

actions!(desktop, [Next, Previous, Close, Quit, TogglePanel, ToggleShell, OpenPalette, ToggleInbox, OpenSettings, OpenFolder]);

/// The palette's key in tests: ⌘K on macOS, Ctrl-K elsewhere.
#[cfg(test)]
const PALETTE_KEY: &str = if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" };

/// The app's keys: ⌘ on macOS, ctrl elsewhere. Off macOS a shell that takes input (the "Terminal"
/// context) keeps ctrl-k, ctrl-w, ctrl-q and ctrl-o for itself: kill the line, delete a word, XON, nano's save.
fn bindings(mac: bool) -> Vec<KeyBinding> {
    let (close, quit, panel, palette) =
        if mac { ("cmd-w", "cmd-q", "cmd-alt-b", "cmd-k") } else { ("ctrl-w", "ctrl-q", "ctrl-alt-b", "ctrl-k") };
    let mut keys = vec![
        KeyBinding::new("tab", Next, None),
        KeyBinding::new("shift-tab", Previous, None),
        KeyBinding::new(close, Close, None),
        KeyBinding::new(quit, Quit, None),
        KeyBinding::new(panel, TogglePanel, None),
        KeyBinding::new("ctrl-`", ToggleShell, None),
        KeyBinding::new(palette, OpenPalette, None),
        KeyBinding::new(if mac { "cmd-," } else { "ctrl-," }, OpenSettings, None),
        KeyBinding::new(if mac { "cmd-o" } else { "ctrl-o" }, OpenFolder, None),
        KeyBinding::new("ctrl-l", ToggleInbox, None),
        // A shell keeps ctrl-l to clear its screen, on every platform.
        KeyBinding::new("ctrl-l", gpui::NoAction, Some("Terminal")),
    ];
    if mac {
        let edit = [
            ("cmd-z", c"undo:"),
            ("cmd-shift-z", c"redo:"),
            ("cmd-x", c"cut:"),
            ("cmd-c", c"copy:"),
            ("cmd-v", c"paste:"),
            ("cmd-a", c"selectAll:"),
        ];
        keys.extend(edit.map(|(key, command)| KeyBinding::new(key, preview::Edit(command), Some("Preview"))));
    } else {
        keys.extend(["ctrl-k", "ctrl-w", "ctrl-q", "ctrl-o"].map(|key| KeyBinding::new(key, gpui::NoAction, Some("Terminal"))));
    }
    keys
}

#[derive(Default)]
struct Shell {
    data: Option<Catalog>,
    project: usize,
    selected: Option<ThreadKey>,
    document: Option<gpui::Entity<ThreadView>>,
    drafts: Vec<gpui::Entity<ThreadView>>,
    tabs: HashMap<ThreadKey, tabs::Tabs>,
    /// The thread whose new-tab menu is open. Another thread's menu is closed.
    adding_tab: Option<ThreadKey>,
    panel: Option<gpui::Entity<panel::Panel>>,
    tree: Option<Worktree>,
    tree_read: Option<gpui::Task<()>>,
    folded: HashSet<ThreadKey>,
    sidebar_scroll: gpui::ScrollHandle,
    project_folded: bool,
    earlier: bool,
    /// Hidden ›, threads hidden until they reply, unfolded.
    hidden_open: bool,
    /// Archived ›, threads hidden for good, unfolded.
    archived_open: bool,
    folded_sections: HashSet<String>,
    marks: sidebar::Marks,
    menu: Option<sidebar::Menu>,
    list_options: Option<sidebar::OptionsMenu>,
    prompt: Option<sidebar::Prompt>,
    worktrees: sidebar::Worktrees,
    opened_at: i64,
    read: HashMap<ThreadKey, i64>,
    /// Threads seen working that have finished since, until they are opened.
    finished: HashSet<ThreadKey>,
    hidden: bool,
    /// The window has no room for a conversation between both sidebars.
    narrow: bool,
    job_list: Option<gpui::Entity<jobs::Jobs>>,
    palette: Option<gpui::Entity<palette::Palette>>,
    inbox: Option<gpui::Entity<inbox::Inbox>>,
    found: palette::Found,
    /// The plan closed last, kept closed over a change of thread as the TUI does.
    plan_closed: Option<(u64, String)>,
    /// New thread or New koala, shown in place of the thread until its agent is in the sidebar.
    new_thread: Option<gpui::Entity<new_thread::NewThread>>,
    /// A new thread left with words on it, back when New thread is opened there again.
    kept_new: Vec<gpui::Entity<new_thread::NewThread>>,
    /// Those as last written down, and what writes them.
    new_written: (Vec<mallee::drafts::NewThread>, Option<gpui::Task<()>>),
    /// A project opened here that no reading of the sidebar has had yet.
    opened: Option<String>,
    relay: Option<gpui::Entity<relay::Relay>>,
    /// Sign-in, the account or a team thread, shown in place of the thread.
    page: Option<relay::Page>,
    /// Every agent mallee knows, and who is signed in, as last read.
    agents: Option<std::sync::Arc<Vec<mallee::agents::AgentInfo>>>,
    accounts: Vec<mallee::accounts::Account>,
    /// While they are being read.
    agents_read: Option<gpui::Task<()>>,
    /// The Machines place, shown instead of the thread.
    machines: Option<machines::Page>,
    /// The agents other machines run in these projects.
    there: machines::There,
    /// By pane: its agent's state when last listed, and the thread its last notification opens.
    states: HashMap<String, State>,
    told: HashMap<String, (Option<String>, ThreadKey)>,
    /// The sidebar's Notes, kept with its page and edit while a thread is shown.
    notes: Option<gpui::Entity<notes::NotesView>>,
    in_notes: bool,
    factory: factory::Factory,
    /// The sidebar's Designs, kept with its canvas while a thread is shown.
    designs: Option<gpui::Entity<designs::DesignsView>>,
    in_designs: bool,
    /// Where the person is and each thread's tabs, as last written down for the next start.
    kept: restart::Kept,
    resume: restart::Resume,
    /// Files of kept words that could not be read, where they are now, until the person closes the line that says so.
    unread_files: Vec<std::path::PathBuf>,
    #[cfg(all(debug_assertions, feature = "proof"))]
    proof_started: bool,
    /// Where the sidebar's rows were last drawn, by title, for a proof run's right-clicks.
    #[cfg(all(debug_assertions, feature = "proof"))]
    proof_spots: std::rc::Rc<std::cell::RefCell<HashMap<String, Bounds<gpui::Pixels>>>>,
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
            #[cfg(all(debug_assertions, feature = "proof"))]
            let start = std::time::Instant::now();
            while let Ok(mut data) = updates.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        shell.with_opened(&mut data);
                        let root = shell.project().map(|p| p.root.as_str());
                        shell.project = data
                            .projects
                            .iter()
                            .position(|p| Some(p.root.as_str()) == root)
                            .unwrap_or(0);
                        #[cfg(all(debug_assertions, feature = "proof"))]
                        if shell.data.is_none()
                            && std::env::var_os("MALLEE_DESKTOP_SHOT").is_some()
                            && let Ok(id) = std::env::var("MALLEE_DESKTOP_THREAD")
                        {
                            // Early snapshots can contain only a pane, or omit a slow provider.
                            let Some((i, thread)) = data
                                .proof_thread(&id)
                                .filter(|(_, t)| t.conversation().is_some())
                            else {
                                if start.elapsed().as_secs() >= 30 {
                                    eprintln!("No local transcript for sidebar thread {id}");
                                    cx.quit();
                                }
                                return;
                            };
                            shell.project = i;
                            shell.selected = Some(thread.key());
                        }
                        shell.finished_since(&data);
                        shell.place_runs(&mut data);
                        shell.marks = sidebar::Marks::read();
                        shell.marks.take_back(&data);
                        shell.notify_since(&data, cx);
                        let first = shell.data.replace(data).is_none();
                        if first && shell.in_notes {
                            shell.open_notes(cx);
                        }
                        shell.follow_there(cx);
                        shell.place_agents(cx);
                        shell.check_filter(cx);
                        shell.sync_inbox(cx);
                        shell.show_listed(cx);
                        shell.prune_tabs();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut shell = Self {
            opened_at: mallee::session::now(),
            marks: sidebar::Marks::read(),
            ..Default::default()
        };
        shell.start_keeping(cx);
        shell.start_relay(cx);
        shell.watch_runs(cx);
        shell.restore_new_threads(cx);
        shell
    }

    fn project(&self) -> Option<&Project> {
        self.data.as_ref()?.projects.get(self.project)
    }

    fn thread(&self) -> Option<&Thread> {
        let key = self.selected.as_ref()?;
        let data = self.data.as_ref()?;
        data.koala.find(key).or_else(|| self.project()?.find(key))
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(doc) = &self.document
            && self.selected.is_some()
            && self.thread().is_none_or(|t| !doc.read(cx).belongs_to(t))
        {
            doc.update(cx, |v, cx| {
                v.compose.replaced = true;
                cx.notify();
            });
            cx.notify();
            return;
        }
        self.show_selected(cx);
    }

    fn show_selected(&mut self, cx: &mut Context<Self>) {
        self.leave_new_thread(cx);
        let mut drafts = std::mem::take(&mut self.drafts);
        drafts.retain(|doc| doc.read(cx).compose.unfinished());
        let current = self.document.take();
        if let Some(doc) = &current {
            self.plan_closed = doc.read(cx).plan.closed.clone();
        }
        let thread = self.thread().or_else(|| self.project()?.threads.first());
        let mut current = current.filter(|doc| {
            let same = thread.is_some_and(|t| doc.read(cx).belongs_to(t));
            if !same && doc.read(cx).compose.unfinished() {
                // One with a queue keeps watching its agent, to send as each turn ends.
                if doc.read(cx).compose.queue.is_empty() {
                    doc.update(cx, |v, cx| v.suspend(cx));
                }
                drafts.push(doc.clone());
            }
            same
        });
        let key = thread.map(Thread::key);
        let active = thread.map(|t| t.head.conv.active);
        self.document = thread
            .filter(|t| t.conversation().is_some() || t.pane.is_some())
            .map(|t| {
                let doc = current
                    .take()
                    .or_else(|| drafts.iter().position(|d| d.read(cx).belongs_to(t)).map(|i| drafts.swap_remove(i)))
                    .unwrap_or_else(|| {
                        let doc = cx.new(|cx| ThreadView::new(t.head.conv.clone(), cx));
                        cx.subscribe(&doc, |_, _, _: &compose::StatusChanged, cx| cx.notify())
                            .detach();
                        cx.subscribe(&doc, |shell, doc, tab: &tabs::Tab, cx| {
                            if shell.document.as_ref() == Some(&doc) {
                                shell.open_tab(tab.clone(), cx);
                            }
                        })
                        .detach();
                        doc
                    });
                doc.update(cx, |v, cx| {
                    if v.plan.closed.is_none() {
                        v.plan.closed = self.plan_closed.clone();
                    }
                    v.reopen(t, cx);
                });
                doc
            });
        self.drafts = drafts;
        self.hand_over(cx);
        self.follow_tabs(key.as_ref());
        if self.adding_tab != key {
            self.adding_tab = None;
        }
        self.selected = key;
        self.resume_tabs();
        if let (Some(doc), Some(thread)) = (&self.document, self.thread()) {
            doc.update(cx, |view, cx| view.set_children(&thread.subs, &self.marks, cx));
        }
        self.read_trees(cx);
        if let Some(key) = self.selected.clone().filter(|_| self.thread_shows()) {
            self.read.extend(active.map(|active| (key.clone(), active)));
            self.mark_read(&key, cx);
        }
        self.bind_jobs(cx);
        self.offer_new_thread(cx);
        cx.notify();
    }

    fn finished_since(&mut self, data: &Catalog) {
        let Some(old) = &self.data else { return };
        let mut was = HashMap::new();
        old.each(&mut |t| {
            was.insert(t.key(), t.state);
        });
        data.each(&mut |t| {
            if t.state == State::Done
                && was.get(&t.key()) == Some(&State::Working)
                && !(self.selected.as_ref() == Some(&t.key()) && self.thread_shows())
            {
                self.finished.insert(t.key());
            }
        });
    }

    /// Opening a thread reads it, for the TUI too.
    fn mark_read(&mut self, key: &ThreadKey, cx: &mut Context<Self>) {
        self.finished.remove(key);
        let Some(lines) = self.data.as_mut().and_then(|d| d.unread.remove(key)) else {
            return;
        };
        cx.background_executor()
            .spawn(async move { keep_read(&mallee::config_file("unread"), lines) })
            .detach();
    }

    fn checkout_project(&self) -> usize {
        self.thread()
            .and_then(|t| t.project)
            .unwrap_or(self.project)
    }

    fn status_project(&self) -> Option<&Project> {
        self.data.as_ref()?.projects.get(self.checkout_project())
    }

    fn select(&mut self, key: ThreadKey, cx: &mut Context<Self>) {
        self.in_notes = false;
        // The ungrouped list holds other projects' threads too.
        if let Some(i) = self.data.as_ref().and_then(|d| d.projects.iter().position(|p| p.find(&key).is_some())) {
            self.project = i;
        }
        self.leave_designs(cx);
        self.selected = Some(key);
        (self.machines, self.page, self.resume.account) = (None, None, None);
        self.show_selected(cx);
        self.focus_preview(cx);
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
        // Git names the checkout's top; the thread may run below it or through a link.
        if self.tree.as_ref().is_some_and(|tree| alone::checkout_path(&cwd, std::iter::once(std::path::Path::new(&tree.path))).is_none()) {
            self.tree = None;
            self.sync_panel(cx);
        }
        let read = cx.background_executor().spawn(async move {
            let tree = panel::checkout_status(&root, &cwd);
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
        self.read_found(cx);
        self.bind_jobs(cx);
        self.sync_panel(cx);
        #[cfg(all(debug_assertions, feature = "proof"))]
        if let Some(path) = std::env::var_os("MALLEE_DESKTOP_SHOT") {
            let capture = move |cx: &mut App| {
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
            };
            if self.panel.is_none()
                && let Ok(section) = std::env::var("MALLEE_DESKTOP_PANEL")
            {
                self.toggle_panel(cx);
                if let Some(panel) = &self.panel {
                    panel.update(cx, |p, cx| p.proof_section(&section, cx));
                }
            }
            if self.proof_preview(cx) || self.proof_review(cx) || self.proof_notes(cx) || self.proof_designs(cx) || self.proof_relay(cx) || self.proof_terminal(cx) || self.proof_palette(cx) || self.proof_inbox(cx) || self.proof_sidebar(cx) || self.proof_plan(cx) || self.proof_new(cx) || self.proof_factory(cx) || self.proof_machines(cx) {
                return cx.notify();
            }
            // ponytail: polls until the thread and the panel have read, fine for a one-shot proof.
            let (doc, panel) = (self.document.clone(), self.panel.clone());
            cx.spawn(async move |_, cx| {
                while !cx.update(|cx| {
                    doc.as_ref().is_none_or(|d| d.read(cx).loaded)
                        && panel.as_ref().is_none_or(|p| p.read(cx).loaded())
                }) {
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                }
                cx.update(capture);
            })
            .detach();
        }
        cx.notify();
    }
}

/// Lines taken off the unread file, one caller at a time: Mark all read reads many threads at once.
fn keep_read(file: &std::path::Path, lines: Vec<(String, String)>) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    for (root, target) in lines {
        let mut now = alone::unread(file, &root);
        if now.remove(&target) {
            alone::keep_unread(file, &root, &now);
        }
    }
}

#[test]
fn threads_read_at_once_all_come_off_the_unread_file() {
    let file = std::env::temp_dir().join(format!("mallee-desktop-unread-{}", std::process::id()));
    let targets: Vec<String> = (0..64).map(|i| format!("local:/shop#%{i}")).collect();
    alone::keep_unread(&file, "/shop", &targets.iter().cloned().collect());
    let start = std::sync::Barrier::new(targets.len());
    std::thread::scope(|s| {
        for t in &targets {
            s.spawn(|| {
                start.wait();
                keep_read(&file, vec![("/shop".into(), t.clone())]);
            });
        }
    });
    assert!(alone::unread(&file, "/shop").is_empty());
    std::fs::remove_file(&file).unwrap();
}

impl Shell {
    /// Says which kept words could not be read, and where they are.
    fn unread_line(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.unread_files.is_empty() {
            return None;
        }
        let t = cx.global::<Theme>();
        let files: Vec<_> = self.unread_files.iter().map(|file| settings::tilde(file)).collect();
        let says = format!("Mallee couldn't read some of what it kept, such as unsent words. Nothing was deleted: {}", files.join(", "));
        let close = sidebar::button(div().flex_none().p(px(6.)).rounded(px(4.)), "unread-files-close".into(), "unread-files-close", false, t)
            .aria_label("Close")
            .child(icon!("x", t.t2).size(px(10.)))
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.unread_files.clear();
                cx.notify();
            }));
        let line = div().flex().flex_none().items_center().gap(px(10.)).px(px(16.)).py(px(8.)).border_b_1().border_color(t.line);
        Some(line.child(div().flex_1().min_w_0().child(says)).child(close))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(restart::Keeps(dir)) = cx.try_global() {
            self.unread_files.extend(mallee::drafts::untold(dir));
        }
        let width = window.viewport_size().width;
        let wide = width >= px(1100.);
        self.narrow = width < px(960.);
        let (notes, designs) = (self.notes_place(cx), self.designs_place(cx));
        let frame = || div().flex_1().min_w_0().min_h_0();
        let new = self.new_thread.is_some() || self.page.is_some();
        // The panel stays beside the relay's pages.
        let away = self.whole_width();
        let (bar, content) = if let Some(view) = &notes {
            (self.notes_bar(view, window, cx), div().flex_1().min_w_0().child(view.clone()))
        } else if let Some(view) = &designs {
            (self.designs_bar(view, window, cx), div().flex_1().min_w_0().child(view.clone()))
        } else {
            let content = match (&self.machines, &self.page, self.new_thread.clone()) {
                (Some(page), ..) => frame().child(self.machines_page(page, cx)),
                (_, Some(page), _) => frame().child(page.view()),
                (.., Some(new)) => frame().flex().flex_col().child(new),
                _ => self.tab_content(wide, cx),
            };
            (self.title_bar(window, cx), content)
        };
        let theme = cx.global::<Theme>();
        div()
            .size_full()
            .relative()
            .flex()
            .bg(theme.bg)
            .text_color(theme.t1)
            .text_size(px(13.5))
            .line_height(px(18.))
            .on_action(cx.listener(|_, _: &Next, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &Previous, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|shell, _: &TogglePanel, window, cx| shell.press_panel(false, window, cx)))
            .on_action(cx.listener(|shell, _: &ToggleShell, _, cx| shell.toggle_shell(cx)))
            .when(!self.sidebar_away(), |root| root.child(self.sidebar(window.keystroke_text_for(&OpenPalette, cx), cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .children(self.unread_line(cx))
                    .child(
                        div().flex().flex_1().min_h_0()
                            .child(content)
                            .children(self.panel.clone().filter(|_| !away)),
                    )
                    .when(!new && !away, |c| c.child(self.status_bar(cx))),
            )
            .children(self.inbox.clone())
            .children(self.sidebar_menus(cx))
            .children(self.worktree_picker(window, cx))
            .children(self.palette.clone())
            .children(bars::resize_edges(window))
    }
}

fn appearance(window: &mut Window, cx: &mut App) {
    let look = cx.global::<Prefs>().look;
    #[cfg(all(debug_assertions, feature = "proof"))]
    if std::env::var_os("MALLEE_DESKTOP_SHOT").is_some() {
        match std::env::var("MALLEE_DESKTOP_THEME").as_deref() {
            Ok("dark") => return cx.set_global(Theme::dark()),
            Ok("light") => return cx.set_global(Theme::light()),
            _ => {}
        }
    }
    cx.set_global(match window.appearance() {
        _ if look == Look::Dark => Theme::dark(),
        _ if look == Look::Light => Theme::light(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme::dark(),
        WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::light(),
    });
    window.refresh();
}

/// ⌘W (ctrl-w off macOS) leaves Notes or Designs for the thread, closes the active tab, else the window when its thread has no other tabs.
/// The app's window: the active one, else the first. X11 without a window manager, and XWayland
/// until focus is reported, name no active window, and ⌘K and ⌘W did nothing there.
pub(crate) fn shell_window(cx: &App) -> Option<gpui::WindowHandle<Shell>> {
    match cx.active_window() {
        Some(window) => window.downcast(),
        None => cx.windows().iter().find_map(|w| w.downcast()),
    }
}

fn close(cx: &mut App) {
    if let Some(settings) = cx.active_window().and_then(|w| w.downcast::<Settings>()) {
        return cx.defer(move |cx| drop(settings.update(cx, |_, window, _| window.remove_window())));
    }
    // The window is still handling the key: updated once it is done.
    let Some(window) = shell_window(cx) else { return };
    cx.defer(move |cx| {
        window
            .update(cx, |shell, window, cx| {
                if shell.leave_menus(window, cx) {
                    shell.focus_back(None, window, cx);
                } else if shell.in_notes {
                    shell.in_notes = false;
                    cx.notify();
                } else if shell.in_designs {
                    shell.leave_designs(cx);
                    shell.offer_new_thread(cx);
                } else if shell.machines.take().is_some() || shell.page.take().is_some() {
                    cx.notify();
                } else if shell.active_tab().is_some() {
                    shell.close_tab(cx);
                } else if shell.current_tabs().is_none_or(|t| t.other.is_empty()) {
                    window.remove_window();
                }
            })
            .ok();
    });
}

/// Started from Finder or a desktop launcher, the app has the system's bare PATH, without the folders
/// mallee, tmux and the agents are in, and could start none of them: take the login shell's PATH, as
/// a terminal would have it. Before any thread starts; a shell that does not answer in 5 s is left be.
fn adopt_login_path() {
    use std::{process::{Command, Stdio}, time::{Duration, Instant}};
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let Ok(mut child) = Command::new(shell)
        .args(["-ilc", "printf '\\n<path>%s</path>' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let start = Instant::now();
    while child.try_wait().ok().flatten().is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut out = String::new();
    let _ = std::io::Read::read_to_string(&mut child.stdout.take().unwrap(), &mut out);
    let current = std::env::var("PATH").unwrap_or_default();
    if let Some(path) = login_path(&out, &current) {
        // SAFETY: no other thread runs yet.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// The login shell's PATH from what it printed, then the folders only the current PATH has.
fn login_path(printed: &str, current: &str) -> Option<String> {
    let login = printed.rsplit_once("<path>")?.1.split_once("</path>")?.0;
    let mut dirs: Vec<&str> = login.split(':').filter(|d| !d.is_empty()).collect();
    if dirs.is_empty() {
        return None;
    }
    for dir in current.split(':') {
        if !dir.is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    Some(dirs.join(":"))
}

#[test]
fn a_launched_app_takes_the_login_shells_path_first() {
    let printed = "welcome banner\n<path>/Users/k/.cargo/bin:/opt/homebrew/bin:/usr/bin</path>";
    assert_eq!(
        login_path(printed, "/usr/bin:/bin:/usr/sbin").as_deref(),
        Some("/Users/k/.cargo/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin")
    );
    assert_eq!(login_path("no answer", "/usr/bin"), None);
    assert_eq!(login_path("<path></path>", "/usr/bin"), None);
}

const ALREADY_OPEN: &str = "Mallee is already open";

/// All that a second app shows.
struct AlreadyOpen;

impl Render for AlreadyOpen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        div().size_full().flex().items_center().justify_center().bg(t.bg).text_color(t.t1).text_size(px(14.)).child(ALREADY_OPEN)
    }
}

/// Says so on the terminal it was started from, else in a small window for a few seconds. Reads and writes no words.
fn say_already_open() {
    if std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        return eprintln!("{ALREADY_OPEN}");
    }
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(|cx| {
        cx.bind_keys(bindings(cfg!(target_os = "macos")));
        #[cfg(target_os = "linux")]
        theme::add_fonts(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_global(Prefs::read());
        settings::dress(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(360.), px(140.)), cx))),
            is_resizable: false,
            app_id: Some("mallee-desktop".into()),
            titlebar: Some(TitlebarOptions { title: Some("Mallee".into()), ..Default::default() }),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            appearance(window, cx);
            cx.new(|_| AlreadyOpen)
        })
        .detach_and_log_err(cx);
        cx.activate(true);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("mallee-desktop {}", mallee::VERSION);
        return;
    }
    // Before anything kept is read.
    match restart::only_one(&mallee::config_file(""), restart::ENDING) {
        // To the end of the process: the last words are written as the app quits.
        Ok(Some(held)) => std::mem::forget(held),
        Ok(None) => return say_already_open(),
        // As on a disk without locks: better open than not at all.
        Err(e) => eprintln!("mallee-desktop can't tell whether another is open: {e}"),
    }
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        adopt_login_path();
    }
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            cx.bind_keys(bindings(cfg!(target_os = "macos")));
            #[cfg(target_os = "linux")]
            theme::add_fonts(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(palette::open);
            cx.on_action(inbox::open);
            cx.on_action(settings::open);
            cx.on_action(new_thread::welcome::open);
            cx.set_global(Prefs::read());
            cx.set_global(restart::Keeps(mallee::config_file("")));
            settings::dress(cx);
            notify::start(cx);
            // Settings alone does not keep the app open.
            cx.on_window_closed(|cx, _| {
                if !cx.windows().iter().any(|w| w.downcast::<Shell>().is_some()) {
                    cx.quit();
                }
            })
            .detach();
            cx.on_action(|_: &Close, cx| close(cx));
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(640.), px(400.))),
                    // Matches the Linux .desktop entry, so the dock shows its icon.
                    app_id: Some("mallee-desktop".into()),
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
    use catalog::Day;
    use mallee::{readers::Conversation, session};
    use std::{io::Write, time::Duration};

    let file = std::env::temp_dir().join(format!("mallee-sidebar-{}.jsonl", std::process::id()));
    let mut log = std::fs::File::create_new(&file).unwrap();
    let message = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"hello"}]}}"#;
    writeln!(log, "{message}").unwrap();
    // Different session ids can share one file.
    let thread = |name: &str, subs| Thread {
        pane: None,
        head: session::head(
            Conversation {
                id: name.into(),
                asked: name.into(),
                agent: "codex",
                file: file.clone(),
                ..Default::default()
            },
            &[],
        ),
        state: State::Idle,
        project: None,
        remote: None,
        day: Day::Today,
        started: 0,
        subs,
    };
    // A resumed transcript in a second worktree keeps its original session id.
    let copy = file.with_extension("copy.jsonl");
    std::fs::copy(&file, &copy).unwrap();
    let mut another = thread("another", vec![]);
    another.head.id = "parent".into();
    another.head.conv.id = "parent".into();
    another.head.conv.file = copy.clone();
    another.state = State::Done;
    let unread = HashMap::from([(another.key(), vec![])]);
    let project = Project {
        root: "/dev/null/mallee".into(),
        threads: vec![
            thread("parent", vec![thread("sub", vec![])]),
            another,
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
    let mut helper = thread("helper", vec![]);
    helper.project = Some(0);
    helper.head.pane = "%12".into();
    helper.head.id.clear();
    let pending = std::mem::take(&mut helper.head.conv);
    let mut cx = gpui::TestAppContext::single();
    cx.set_global(Theme::dark());
    let (view, cx) = cx.add_window_view(|_, _| Shell {
        data: Some(Catalog {
            projects: vec![project, other],
            koala: thread("koala", vec![helper]),
            unread,
        }),
        ..Default::default()
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    let click = |cx: &mut gpui::VisualTestContext, name| {
        let row = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("missing {name}"));
        cx.simulate_click(row.center(), Default::default());
        cx.run_until_parked();
    };
    let selected = |cx: &mut gpui::VisualTestContext, title: &str| {
        view.read_with(cx, |s, cx| {
            let thread = s.thread().unwrap();
            assert_eq!(thread.title(), title);
            assert_eq!(s.selected, Some(thread.key()));
            let doc = s.document.as_ref().unwrap();
            assert!(doc.read(cx).follows(&thread.head.conv));
            assert!(doc.read(cx).loaded);
            doc.downgrade()
        })
    };
    assert!(cx.debug_bounds("mallee").unwrap().top() < cx.debug_bounds("parent").unwrap().top());
    assert!(cx.debug_bounds("parent").unwrap().top() < cx.debug_bounds("other").unwrap().top());
    assert!(cx.debug_bounds("other thread").is_none());
    assert_eq!(cx.debug_bounds("icon-mallee").unwrap().size.width, px(16.));
    assert_eq!(cx.debug_bounds("icon-codex").unwrap().size.width, px(14.));
    let idle = cx.debug_bounds("badge-parent").unwrap();
    assert_eq!(idle.size.width, cx.debug_bounds("badge-another").unwrap().size.width);
    assert_eq!(idle.size.width, px(25.));
    let state = cx.debug_bounds("state-another").unwrap();
    assert!(state.right() <= cx.debug_bounds("unread-another").unwrap().left());
    assert!(cx.debug_bounds("old").is_none());
    assert!(cx.debug_bounds("checkout-main").is_none());
    click(cx, "sub");
    let sub = selected(cx, "sub");
    assert_eq!(cx.debug_bounds("sub").unwrap().size.height, px(44.));
    assert_eq!(cx.debug_bounds("parent").unwrap().size.height, px(28.));
    let list = sub.read_with(cx, |v, _| v.list.clone()).unwrap();
    // The composer is the last item in the same scrolling document.
    assert_eq!(list.item_count(), 2);
    writeln!(log, "{message}").unwrap();
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(list.item_count(), 3);
    // Folding a selected sub returns to the parent. Folding a sibling leaves selection alone.
    click(cx, "sub");
    assert!(sub.upgrade().is_some());
    click(cx, "toggle-parent");
    assert!(sub.upgrade().is_none());
    let parent = selected(cx, "parent");
    writeln!(log, "{message}").unwrap();
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(list.item_count(), 3);
    assert_eq!(parent.read_with(cx, |v, _| v.list.item_count()).unwrap(), 4);
    click(cx, "another");
    click(cx, "toggle-parent");
    click(cx, "toggle-parent");
    view.read_with(cx, |s, _| {
        assert!(s.folded.contains(&s.project().unwrap().threads[0].key()));
        assert_eq!(s.thread().unwrap().head.conv.file, copy);
    });
    selected(cx, "another");
    click(cx, "still waiting");
    selected(cx, "still waiting");
    assert!(cx.debug_bounds("unread-another").is_none());
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads[1]
            .head
            .conv
            .active += 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("unread-another").is_some());
    click(cx, "Earlier");
    assert!(view.read_with(cx, |s, _| s.earlier));
    click(cx, "old");
    selected(cx, "old");
    // The project list scrolls independently of the fixed utility rows.
    cx.simulate_resize(size(px(800.), px(400.)));
    let notes = cx.debug_bounds("sidebar-notes").unwrap();
    let scroll = view.read_with(cx, |s, _| s.sidebar_scroll.clone());
    assert!(scroll.max_offset().y > px(0.));
    cx.simulate_event(gpui::ScrollEvent {
        position: scroll.bounds().center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(-scroll.offset().y, scroll.max_offset().y);
    assert!(cx.debug_bounds("other").unwrap().bottom() <= notes.top());
    assert_eq!(cx.debug_bounds("sidebar-notes").unwrap(), notes);
    cx.simulate_resize(size(px(1440.), px(900.)));
    click(cx, "mallee");
    assert!(cx.debug_bounds("parent").is_none());
    selected(cx, "old");
    click(cx, "mallee");
    assert!(cx.debug_bounds("old").is_some());
    click(cx, "other");
    selected(cx, "other thread");
    assert!(!view.read_with(cx, |s, _| s.earlier));
    assert!(cx.debug_bounds("parent").is_none());
    // Koala's helper works in the first project while the sidebar browses the second.
    click(cx, "helper");
    view.update(cx, |s, cx| {
        assert_eq!(s.project().unwrap().name(), "other");
        assert_eq!(s.status_project().unwrap().name(), "mallee");
        assert!(s.document.is_none());
        // The pane was selected before its first transcript arrived.
        let head = &mut s.data.as_mut().unwrap().koala.subs[0].head;
        head.id = pending.id.clone();
        head.conv = pending;
        s.open_selected(cx);
    });
    cx.run_until_parked();
    let helper = selected(cx, "helper");
    click(cx, "toggle-koala");
    assert!(cx.debug_bounds("helper").is_none());
    assert!(helper.upgrade().is_none());
    let koala = selected(cx, "koala");
    // A folded row shows no count; koala's rollup lines up under Inbox's.
    view.update(cx, |s, cx| {
        let data = s.data.as_mut().unwrap();
        data.koala.subs[0].state = State::Waiting;
        data.koala.subs[0].pane = Some(std::sync::Arc::new(mallee::mux::Pane { id: "%12".into(), ..Default::default() }));
        cx.notify();
    });
    cx.run_until_parked();
    let inbox = cx.debug_bounds("state-inbox").unwrap();
    let rollup = cx.debug_bounds("state-koala").unwrap();
    assert_eq!(rollup.right(), inbox.right());
    assert!(rollup.left() > cx.debug_bounds("icon-mallee").unwrap().right() + px(100.));
    click(cx, "toggle-koala");
    assert!(cx.debug_bounds("helper").is_some());
    click(cx, "koala");
    click(cx, "sidebar-toggle");
    assert!(view.read_with(cx, |s, _| s.hidden));
    click(cx, "sidebar-toggle");
    assert!(!view.read_with(cx, |s, _| s.hidden));
    assert!(koala.upgrade().is_some());
    // ⌘W (ctrl-w off macOS) closes the open tab once the window has handled the key.
    cx.update(|_, cx| {
        cx.bind_keys(bindings(cfg!(target_os = "macos")));
        cx.on_action(|_: &Close, cx| close(cx));
    });
    view.update(cx, |s, cx| s.open_tab(tabs::Tab::File("/dev/null".into()), cx));
    assert!(view.read_with(cx, |s, _| s.active_tab().is_some()));
    cx.deactivate_window();
    cx.simulate_keystrokes("secondary-w");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.active_tab().is_none()));
    std::fs::remove_file(file).unwrap();
    std::fs::remove_file(copy).unwrap();
}

#[cfg(test)]
#[test]
fn a_thread_that_finishes_unopened_stays_unread_until_opened() {
    use catalog::Day;
    let catalog = |state, at| {
        let mut head = mallee::types::ConversationHead {
            pane: "%4".into(),
            ..Default::default()
        };
        // Finishing within the second the thread was last seen must still count.
        head.conv.active = at;
        Catalog {
            projects: vec![Project {
                root: "/dev/null/app".into(),
                threads: vec![Thread {
                    head,
                    pane: None,
                    state,
                    project: Some(0),
                    remote: None,
                    subs: vec![],
                    day: Day::Today,
                    started: 0,
                }],
            }],
            koala: Thread {
                head: Default::default(),
                pane: None,
                state: State::Idle,
                project: None,
                remote: None,
                subs: vec![],
                day: Day::Today,
                started: 0,
            },
            unread: HashMap::new(),
        }
    };
    let mut shell = Shell::default();
    let key = ThreadKey::Pane("%4".into());
    shell.read.insert(key.clone(), 5);
    shell.data = Some(catalog(State::Working, 5));
    let done = catalog(State::Done, 5);
    shell.finished_since(&done);
    shell.data = Some(done);
    let thread = &shell.data.as_ref().unwrap().projects[0].threads[0];
    assert!(shell.unread(thread, &key));
    shell.selected = Some(key.clone());
    assert!(!shell.unread(thread, &key));
}
