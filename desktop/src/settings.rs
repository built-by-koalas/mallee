//! Settings (frame `settings`), a small window of its own: how the app looks, the agent a new thread starts with,
//! agents and their accounts, memory, and the keys. Each reads and writes the file the terminal app and the CLI use;
//! only the theme and the reading size are the desktop's own (`~/.config/mallee/desktop`).
use crate::{
    OpenPalette, OpenSettings, Shell, Theme, ToggleInbox, TogglePanel, ToggleShell, bars,
    icons::agent_icon,
    notes::text::{Key, Text},
    sidebar,
};
use gpui::{
    Action, AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, Global, MouseButton, Pixels, Role, Stateful,
    TitlebarOptions, Window, WindowAppearance, WindowBounds, WindowOptions, anchored, deferred, div, point, prelude::*,
    px, size,
};
use mallee::{
    accounts::{Account, LoggedIn},
    agents::AgentInfo,
    config_file, kept,
    memory::{self, Fact},
    notify,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Dark,
    Light,
    System,
}

/// What the desktop keeps for itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Prefs {
    pub look: Look,
    /// Points of a thread's prose; a note's follows it.
    pub reading: u8,
}

impl Global for Prefs {}

const READING: u8 = 16;
const SIZES: [u8; 6] = [14, 15, 16, 17, 18, 20];

impl Prefs {
    pub fn read() -> Self {
        let kept = kept::values("desktop");
        let value = |key: &str| kept.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        Self {
            look: match value("theme") {
                Some("dark") => Look::Dark,
                Some("light") => Look::Light,
                _ => Look::System,
            },
            reading: value("reading").and_then(|v| v.parse().ok()).filter(|v| SIZES.contains(v)).unwrap_or(READING),
        }
    }

}

/// A size of the prose, `at` the default reading size, at the one chosen.
pub(crate) fn prose(at: f32, cx: &App) -> Pixels {
    let reading = cx.try_global::<Prefs>().map_or(READING, |p| p.reading);
    px((at * f32::from(reading) / f32::from(READING)).round())
}

/// The system's native window frame in the theme chosen; macOS then says so in each window's appearance.
pub(crate) fn dress(cx: &App) {
    cx.set_window_appearance(match cx.global::<Prefs>().look {
        Look::Dark => Some(WindowAppearance::Dark),
        Look::Light => Some(WindowAppearance::Light),
        Look::System => None,
    });
}

/// "Signed in", "Not signed in", or nothing where the agent keeps it out of sight.
pub(crate) fn signed(account: &Account) -> Option<&'static str> {
    match account.logged_in {
        LoggedIn::Yes => Some("Signed in"),
        LoggedIn::No => Some("Not signed in"),
        LoggedIn::Unknown => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    General,
    Agents,
    Memory,
    Keys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Reading,
    Agent,
}

/// A memory file, its facts, and the field that adds one.
struct Remembered {
    title: String,
    file: PathBuf,
    facts: Vec<Fact>,
    field: Entity<Text>,
}

pub(crate) struct Settings {
    shell: Entity<Shell>,
    page: Page,
    menu: Option<Menu>,
    /// The agent and model a new thread starts with.
    start: (String, String),
    notify: bool,
    places: Result<Vec<String>, String>,
    memory: Vec<Remembered>,
    /// The root of the project whose memory is there too.
    root: String,
    /// The fact asked about before it is forgotten: its file's place and its number.
    forgetting: Option<(usize, u32)>,
    /// Why the last change was not kept.
    failed: Option<String>,
    focus: FocusHandle,
}

pub(crate) fn open(_: &OpenSettings, cx: &mut App) {
    // The window is still dispatching the key.
    cx.defer(|cx| {
        if let Some(open) = cx.windows().iter().find_map(|w| w.downcast::<Settings>()) {
            open.update(cx, |_, window, _| window.activate_window()).ok();
            return;
        }
        let shell = cx.windows().iter().find_map(|w| w.downcast::<Shell>()).and_then(|w| w.entity(cx).ok());
        let Some(shell) = shell else { return };
        let bounds = Bounds::centered(None, size(px(720.), px(520.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            is_resizable: false,
            app_id: Some("mallee-desktop".into()),
            titlebar: Some(TitlebarOptions {
                title: Some("Settings".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(12.))),
            }),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            window.observe_window_appearance(crate::appearance).detach();
            cx.new(|cx| Settings::new(shell, window, cx))
        })
        .detach_and_log_err(cx);
    });
}

/// `path` as a person writes it, with ~ for the home folder.
pub(crate) fn tilde(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

fn agent_words(agent: &str, model: &str) -> String {
    if model.is_empty() { agent.to_owned() } else { format!("{agent} · {}", mallee::session::model_name(model)) }
}

/// A row's name, what it does under it, and its control.
fn row(name: impl Into<String>, about: impl Into<String>, control: impl IntoElement, t: &Theme) -> Div {
    div()
        .min_h(px(55.))
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(14.))
        .border_b_1()
        .border_color(t.line)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(13.)).line_height(px(17.)).child(name.into()))
                .child(div().mt(px(1.)).text_size(px(11.5)).line_height(px(15.)).text_color(t.t3).child(about.into())),
        )
        .child(control)
}

fn heading(text: impl Into<String>, t: &Theme) -> Div {
    div().pt(px(10.)).pb(px(3.)).text_size(px(11.5)).line_height(px(16.)).text_color(t.t3).child(text.into())
}

fn quiet(text: impl Into<String>, t: &Theme) -> Div {
    div().flex_none().text_size(px(12.)).text_color(t.t2).child(text.into())
}

impl Settings {
    fn new(shell: Entity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        shell.update(cx, |s, cx| s.read_agents(cx));
        cx.observe(&shell, |s, _, cx| {
            s.follow_project(cx);
            cx.notify();
        })
        .detach();
        // What changed elsewhere, a sign-in or a fact, shows once the person is back.
        cx.observe_window_activation(window, |s, window, cx| {
            if window.is_window_active() {
                s.shell.update(cx, |shell, cx| shell.read_agents(cx));
                s.read(cx);
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut settings = Self {
            shell,
            page: Page::General,
            menu: None,
            start: Default::default(),
            notify: true,
            places: Ok(vec![]),
            memory: vec![],
            root: String::new(),
            forgetting: None,
            failed: None,
            focus,
        };
        settings.add_memory("In every project".into(), memory::global_file(), "Add a fact for every project", cx);
        settings.follow_project(cx);
        settings.read(cx);
        settings
    }

    fn add_memory(&mut self, title: String, file: PathBuf, hint: &'static str, cx: &mut Context<Self>) {
        let i = self.memory.len();
        let field = cx.new(|cx| Text::new("", hint, 20., cx));
        cx.subscribe(&field, move |s: &mut Self, field, key: &Key, cx| match key {
            Key::Enter => s.remember(i, cx),
            Key::Escape => field.update(cx, |f, cx| f.clear(cx)),
            Key::Up | Key::Down | Key::Save => {}
        })
        .detach();
        let facts = memory::read(&file);
        self.memory.push(Remembered { title, file, facts, field });
    }

    /// The memory of the project the app is on now, never another's: found again as that changes.
    fn follow_project(&mut self, cx: &mut Context<Self>) {
        let project = self.shell.read(cx).project().map(|p| (p.name().to_owned(), p.root.clone()));
        let (name, root) = project.unwrap_or_default();
        if root == self.root {
            return;
        }
        self.root.clone_from(&root);
        self.memory.truncate(1);
        self.forgetting = None;
        let dir = root.clone();
        let found = cx.background_spawn(async move { memory::repo_file_in(Path::new(&dir)) });
        cx.spawn(async move |this, cx| {
            let Some(file) = found.await else { return };
            this.update(cx, |s, cx| {
                if s.root == root && s.memory.len() == 1 {
                    s.add_memory(format!("In {name}"), file, "Add a fact for this project", cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Everything as its file has it now.
    fn read(&mut self, cx: &mut Context<Self>) {
        self.start = mallee::session::last_chosen().unwrap_or_else(|| ("claude".into(), String::new()));
        self.notify = notify::on();
        self.places = mallee::branch::place_names();
        for m in &mut self.memory {
            m.facts = memory::read(&m.file);
        }
        cx.notify();
    }

    fn done(&mut self, result: Result<(), String>, cx: &mut Context<Self>) {
        self.failed = result.err();
        self.menu = None;
        self.read(cx);
    }

    /// Keeps the one value changed, then shows what the file has: nothing changes on screen that was not kept.
    fn set_pref(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let kept = kept::set_value("desktop", key, Some(value)).map(drop);
        if kept.is_ok() {
            cx.set_global(Prefs::read());
            dress(cx);
            crate::appearance(window, cx);
            cx.refresh_windows();
        }
        self.done(kept, cx);
    }

    fn remember(&mut self, i: usize, cx: &mut Context<Self>) {
        let m = &self.memory[i];
        let fact = m.field.read(cx).text().trim().to_owned();
        if fact.is_empty() {
            return;
        }
        let added = memory::add(&m.file, &fact, "").map(drop);
        if added.is_ok() {
            m.field.update(cx, |f, cx| f.clear(cx));
        }
        self.done(added, cx);
    }

    fn agents<'a>(&self, cx: &'a App) -> Option<&'a [AgentInfo]> {
        self.shell.read(cx).agents.as_ref().map(|a| a.as_slice())
    }

    /// A box that opens `menu` under it.
    fn select(&self, menu: Menu, shown: Div, items: Vec<Stateful<Div>>, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let (open, hover) = (self.menu == Some(menu), t.hov);
        div()
            .id(("select", menu as usize))
            .debug_selector(move || format!("select-{menu:?}"))
            .role(Role::Button)
            .aria_expanded(open)
            .relative()
            .flex_none()
            .h(px(26.))
            .pl(px(10.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .border_1()
            .border_color(t.line2)
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(12.))
            .hover(move |s| s.bg(hover))
            .child(shown)
            .child(icon!("updown", t.t3).size(px(13.)))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.menu = (!open).then_some(menu);
                cx.notify();
            }))
            .when(open, |d| {
                let list = div()
                    .id("select-menu")
                    .role(Role::Menu)
                    .min_w(px(120.))
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .p(px(5.))
                    .rounded(px(8.))
                    .bg(t.pop)
                    .border_1()
                    .border_color(t.line2)
                    .shadow_lg()
                    .occlude()
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            s.menu = None;
                            cx.notify();
                        }),
                    )
                    .children(items);
                d.child(div().absolute().right_0().top(px(28.)).child(deferred(
                    anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(list),
                )))
            })
    }

    fn item(&self, id: String, name: String, on: bool, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let hover = t.hov;
        div()
            .id(id.clone())
            .debug_selector(move || format!("pick-{id}"))
            .role(Role::MenuItem)
            .aria_selected(on)
            .h(px(26.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded(px(5.))
            .cursor_pointer()
            .whitespace_nowrap()
            .when(on, |r| r.bg(t.sel))
            .when(!on, |r| r.hover(move |s| s.bg(hover)))
            .child(name)
    }

    fn general(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>();
        let prefs = *cx.global::<Prefs>();
        let look = div().flex().flex_none().gap(px(2.)).p(px(2.)).border_1().border_color(t.line2).rounded(px(6.));
        let look = look.children([Look::Dark, Look::Light, Look::System].map(|look| {
            let on = prefs.look == look;
            div()
                .id(("look", look as usize))
                .debug_selector(move || format!("look-{look:?}"))
                .role(Role::RadioButton)
                .aria_label(format!("{look:?}"))
                .aria_selected(on)
                .h(px(21.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if on { t.t1 } else { t.t2 })
                .when(on, |s| s.bg(t.sel))
                .child(format!("{look:?}"))
                .on_click(cx.listener(move |s, _, window, cx| s.set_pref("theme", &format!("{look:?}").to_lowercase(), window, cx)))
        }));
        let sizes = SIZES.map(|reading| {
            self.item(format!("{reading}"), format!("{reading} pt"), prefs.reading == reading, cx)
                .on_click(cx.listener(move |s, _, window, cx| s.set_pref("reading", &reading.to_string(), window, cx)))
        });
        let reading = self.select(Menu::Reading, div().child(format!("{} pt", prefs.reading)), sizes.into(), cx);
        let (agent, model) = &self.start;
        let choices = self.agents(cx).into_iter().flatten().filter(|a| a.installed);
        let choices = choices.flat_map(|a| {
            let models = a.models.iter().map(|m| {
                // Two providers' of one name are told apart by the whole id.
                let named = |id: &str| mallee::session::model_name(id);
                let twin = a.models.iter().any(|o| o.id != m.id && named(&o.id) == named(&m.id));
                let words = if twin { format!("{} · {}", a.name, m.id) } else { agent_words(&a.name, &m.id) };
                (a.name.clone(), m.id.clone(), words)
            });
            std::iter::once((a.name.clone(), String::new(), a.name.clone())).chain(models)
        });
        let choices = choices.map(|(a, m, words)| {
            let on = a == *agent && m == *model;
            self.item(format!("{a} {m}"), words, on, cx)
                .on_click(cx.listener(move |s, _, _, cx| s.done(mallee::session::choose(&a, &m), cx)))
        });
        let mut choices: Vec<_> = choices.collect();
        if choices.is_empty() {
            let why = if self.agents(cx).is_none() { "Looking for agents…" } else { "No agent is installed here" };
            choices.push(div().id("none").debug_selector(|| "no-agents".into()).p(px(8.)).text_color(t.t3).child(why));
        }
        let shown = div().flex().items_center().gap(px(6.)).child(agent_icon(agent, 14., t)).child(agent_words(agent, model));
        let start = self.select(Menu::Agent, shown, choices, cx);
        let on = self.notify;
        let switch = div()
            .id("notifications")
            .debug_selector(|| "notifications".into())
            .role(Role::Switch)
            .aria_label("Notifications")
            .aria_toggled(on.into())
            .flex_none()
            .w(px(30.))
            .h(px(17.))
            .p(px(2.))
            .flex()
            .when(on, |s| s.justify_end())
            .rounded(px(9.))
            .bg(if on { t.t1.opacity(0.25) } else { t.sel })
            .cursor_pointer()
            .child(div().size(px(13.)).rounded_full().bg(if on { t.t1 } else { t.t3 }))
            .on_click(cx.listener(move |s, _, _, cx| s.done(notify::set_on(!on), cx)));
        // macOS takes notifications only from an app in a bundle.
        let when = if cfg!(target_os = "macos") && !std::env::current_exe().is_ok_and(|p| crate::notify::in_app(&p)) {
            "When an agent asks or finishes; only once mallee is installed as an app"
        } else {
            "When an agent asks or finishes while mallee is behind; muted threads stay quiet"
        };
        let places = match &self.places {
            Ok(names) if names.is_empty() => "Named after the branch".into(),
            Ok(names) => names.join(", "),
            Err(why) => why.clone(),
        };
        let system = if cfg!(target_os = "macos") { "macOS" } else { "system" };
        vec![
            heading("Appearance", t).pt(px(6.)).into_any_element(),
            row("Theme", format!("Follows {system} appearance, or stays dark or light"), look, t).into_any_element(),
            row("Reading size", "Document prose in threads and notes", reading, t).into_any_element(),
            heading("Agents", t).into_any_element(),
            row("Default agent", "Used for New Thread; follows the last one started", start, t).into_any_element(),
            row("Notifications", when, switch, t).into_any_element(),
            heading("Workspace", t).into_any_element(),
            row(
                "Worktree names",
                format!("Reads {}", tilde(&config_file("places.toml"))),
                div()
                    .max_w(px(240.))
                    .truncate()
                    .font_family(crate::theme::mono(cx))
                    .text_size(px(12.))
                    .text_color(t.t2)
                    .child(places),
                t,
            )
            .border_b_0()
            .into_any_element(),
        ]
    }

    fn agents_page(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>();
        let Some(agents) = self.agents(cx) else {
            return vec![heading("Looking for agents…", t).into_any_element()];
        };
        let mut rows = vec![];
        for a in agents {
            let line = |name: &str, about: String, state: &str| {
                let icon = agent_icon(&a.name, 16., t).when(!a.installed, |i| i.opacity(0.5));
                div().flex().items_center().gap(px(10.)).child(icon).child(
                    row(name, about, quiet(state, t).when(!a.installed, |s| s.text_color(t.t3)), t).flex_1().min_w_0(),
                )
            };
            if !a.installed {
                rows.push(line(&a.name, format!("Install {} to use it here", a.name), "Not installed").into_any_element());
                continue;
            }
            let accounts: Vec<_> = self.shell.read(cx).accounts.iter().filter(|x| x.agent == a.name).collect();
            if accounts.is_empty() {
                rows.push(line(&a.name, "Keeps its own sign-in".into(), "Installed").into_any_element());
            }
            for account in accounts {
                let name = if account.default { a.name.clone() } else { format!("{} · {}", a.name, account.name) };
                let state = signed(account).unwrap_or("Installed");
                rows.push(line(&name, tilde(Path::new(&account.home)), state).into_any_element());
            }
        }
        rows
    }

    fn memory_page(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>();
        let act = |id: String, name: &'static str| {
            let hover = t.hov;
            div()
                .id(id.clone())
                .debug_selector(move || id)
                .role(Role::Button)
                .aria_label(name)
                .flex_none()
                .px(px(7.))
                .py(px(2.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(t.t2)
                .hover(move |s| s.bg(hover))
                .child(name)
        };
        let mut rows = vec![];
        for (i, m) in self.memory.iter().enumerate() {
            rows.push(heading(m.title.clone(), t).into_any_element());
            for fact in &m.facts {
                let n = fact.n;
                let asked = self.forgetting == Some((i, n));
                let line = div()
                    .py(px(8.))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(div().flex_1().min_w_0().text_size(px(13.)).line_height(px(18.)).child(fact.fact.clone()));
                let line = if asked {
                    line.child(act(format!("keep-{i}-{n}"), "Keep").on_click(cx.listener(|s, _, _, cx| {
                        s.forgetting = None;
                        cx.notify();
                    })))
                    .child(act(format!("forget-{i}-{n}"), "Forget it").text_color(t.fail).on_click(cx.listener(
                        move |s, _, _, cx| {
                            s.forgetting = None;
                            let gone = memory::rm(&s.memory[i].file, n).map(drop);
                            s.done(gone, cx);
                        },
                    )))
                } else {
                    line.child(act(format!("ask-forget-{i}-{n}"), "Forget…").on_click(cx.listener(move |s, _, _, cx| {
                        s.forgetting = Some((i, n));
                        cx.notify();
                    })))
                };
                rows.push(line.into_any_element());
            }
            rows.push(
                div()
                    .mt(px(8.))
                    .mb(px(6.))
                    .px(px(10.))
                    .py(px(5.))
                    .border_1()
                    .border_color(t.line2)
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .child(m.field.clone())
                    .into_any_element(),
            );
        }
        let about = "Every agent mallee starts is told these. Enter keeps a new one.";
        rows.push(heading(about, t).into_any_element());
        rows
    }

    fn keys_page(&self, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>();
        let keys: [(&str, &dyn Action); 8] = [
            ("Search threads, files, notes and commands", &OpenPalette),
            ("Inbox", &ToggleInbox),
            ("Open folder", &crate::OpenFolder),
            ("Right sidebar", &TogglePanel),
            ("Shell", &ToggleShell),
            ("Close the tab, else the window", &crate::Close),
            ("Settings", &OpenSettings),
            ("Quit", &crate::Quit),
        ];
        let mut rows: Vec<_> = keys
            .map(|(name, action)| {
                div()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(t.line)
                    .text_size(px(13.))
                    .child(div().flex_1().child(name))
                    .child(quiet(window.keystroke_text_for(action, cx), t))
                    .into_any_element()
            })
            .into();
        let terminal = format!("The terminal app's keys are its own, in {}", tilde(&config_file("keys.toml")));
        rows.push(heading(terminal, t).into_any_element());
        rows
    }

    fn nav(&self, page: Page, icon: gpui::Svg, note: String, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let name = format!("{page:?}");
        sidebar::button(sidebar::row().h(px(30.)).px(px(14.)), format!("settings-{name}"), &name, self.page == page, t)
            .child(icon)
            .child(div().flex_1().child(name.clone()))
            .child(div().text_size(px(12.)).text_color(t.t3).child(note))
            .on_click(cx.listener(move |s, _, _, cx| {
                (s.page, s.menu, s.forgetting) = (page, None, None);
                s.read(cx);
            }))
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let rows = match self.page {
            Page::General => self.general(cx),
            Page::Agents => self.agents_page(cx),
            Page::Memory => self.memory_page(cx),
            Page::Keys => self.keys_page(window, cx),
        };
        let nav = div()
            .w(px(184.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.side)
            .border_r_1()
            .border_color(t.line)
            .child(
                bars::top_strip(t.line)
                    .pl(px(if cfg!(target_os = "macos") { 78. } else { 14. }))
                    .text_size(px(12.5))
                    .text_color(t.t3)
                    .child("Settings")
                    .child(bars::drag()),
            )
            .child(
                div()
                    .flex_1()
                    .py(px(6.))
                    .child(self.nav(Page::General, icon!("gear", t.t2), String::new(), cx))
                    .child(self.nav(Page::Agents, icon!("term", t.t2), self.start.0.clone(), cx))
                    .child(self.nav(Page::Memory, icon!("note", t.t2), String::new(), cx))
                    .child(self.nav(Page::Keys, icon!("keyboard", t.t2), String::new(), cx)),
            )
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(t.line)
                    .text_size(px(12.))
                    .text_color(t.t3)
                    .child(agent_icon("mallee", 15., &t))
                    .child(format!("mallee {}", mallee::VERSION)),
            );
        let page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                bars::top_strip(t.line)
                    .pl(px(24.))
                    .pr(px(14.))
                    .child(format!("{:?}", self.page))
                    .child(bars::drag())
                    .children(bars::window_controls(window, &t)),
            )
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(24.))
                    .pt(px(4.))
                    .pb(px(12.))
                    .children(rows)
                    .children(self.failed.clone().map(|why| {
                        div().pt(px(10.)).text_size(px(12.)).text_color(t.fail).child(format!("Not kept: {why}"))
                    })),
            );
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(t.bg)
            .font_family(".SystemUIFont")
            .text_color(t.t1)
            .text_size(px(13.5))
            .line_height(px(18.))
            .on_action(cx.listener(|_, _: &crate::Next, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &crate::Previous, window, cx| window.focus_prev(cx)))
            .child(nav)
            .child(page)
    }
}

#[cfg(test)]
mod tests;
