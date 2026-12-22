use crate::{
    Shell, Theme, Thread,
    icons::{agent_icon, state_glyph},
};
use gpui::{
    AnyElement, Context, CursorStyle, Decorations, Div, Hsla, ResizeEdge, Role, Window, div, prelude::*, px, relative,
};

use crate::tabs::Tab;
use gpui::{MouseButton, Stateful, anchored, deferred};

/// The threads over the selected one, the topmost first.
fn parents<'a>(parent: &'a Thread, selected: &Thread) -> Option<Vec<&'a Thread>> {
    parent.subs.iter().find_map(|sub| {
        let mut path = if std::ptr::eq(sub, selected) { vec![] } else { parents(sub, selected)? };
        path.insert(0, parent);
        Some(path)
    })
}

fn agent_label(agent: &str, model: &str) -> String {
    let model = mallee::session::model_name(model);
    [agent, &model]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(crate) fn top_strip(line: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .flex_none()
        .h(px(38.))
        .border_b_1()
        .border_color(line)
}

/// Room for the traffic lights on macOS. Elsewhere the bars start near the edge.
const LIGHTS: f32 = if cfg!(target_os = "macos") { 82. } else { 10. };

/// Empty title-bar space. Off macOS it moves the window, maximises it on a double click and opens the
/// window menu on a right click; macOS does all that under its own transparent title bar.
pub(crate) fn drag() -> Div {
    let space = div().flex_1().h_full();
    if cfg!(target_os = "macos") {
        return space;
    }
    space
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 { window.zoom_window() } else { window.start_window_move() }
        })
        .on_mouse_down(MouseButton::Right, |event, window, _| window.show_window_menu(event.position))
}

/// Minimise, maximise and close, drawn only when the window draws its own frame (GNOME on Wayland).
pub(crate) fn window_controls(window: &Window, t: &Theme) -> Option<Div> {
    if !matches!(window.window_decorations(), Decorations::Client { .. }) {
        return None;
    }
    let hover = t.hov;
    let button = |id: &'static str, label: &'static str, glyph: AnyElement, act: fn(&mut Window)| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .flex()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded_full()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(glyph)
            .on_click(move |_, window, _| act(window))
    };
    let glyph = |text: &'static str| div().text_size(px(14.)).text_color(t.t2).child(text).into_any_element();
    Some(
        div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .ml(px(8.))
            .child(button("window-minimize", "Minimise", glyph("–"), |w| w.minimize_window()))
            .child(button("window-maximize", "Maximise", glyph("□"), |w| w.zoom_window()))
            .child(button("window-close", "Close window", icon!("x", t.t2).size(px(10.)).into_any_element(), |w| {
                w.remove_window()
            })),
    )
}

/// Edges and corners that resize a window drawing its own frame.
pub(crate) fn resize_edges(window: &Window) -> Vec<Div> {
    if !matches!(window.window_decorations(), Decorations::Client { .. }) {
        return vec![];
    }
    let edge = px(5.);
    let corner = px(10.);
    [
        (ResizeEdge::Top, CursorStyle::ResizeUpDown, div().top_0().left(corner).right(corner).h(edge)),
        (ResizeEdge::Bottom, CursorStyle::ResizeUpDown, div().bottom_0().left(corner).right(corner).h(edge)),
        (ResizeEdge::Left, CursorStyle::ResizeLeftRight, div().left_0().top(corner).bottom(corner).w(edge)),
        (ResizeEdge::Right, CursorStyle::ResizeLeftRight, div().right_0().top(corner).bottom(corner).w(edge)),
        (ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight, div().top_0().left_0().size(corner)),
        (ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight, div().bottom_0().right_0().size(corner)),
        (ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft, div().top_0().right_0().size(corner)),
        (ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft, div().bottom_0().left_0().size(corner)),
    ]
    .into_iter()
    .map(|(at, cursor, d)| {
        d.absolute().cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(at);
        })
    })
    .collect()
}

fn tool() -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(26.))
        .h(px(24.))
        .rounded(px(6.))
}

impl Shell {
    fn toggle(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let hover = theme.hov;
        let focus = theme.tint_s;
        // Its mark beside Inbox is out of sight with the sidebar.
        let waits = self.sidebar_away() && self.inbox_waits();
        tool()
            .relative()
            .id("sidebar-toggle")
            .debug_selector(|| "sidebar-toggle".into())
            .focusable()
            .tab_stop(true)
            .focus_visible(move |r| r.bg(focus))
            .role(Role::Button)
            .aria_label(if waits {
                "Show sidebar: an agent waits for you"
            } else if self.sidebar_away() {
                "Show sidebar"
            } else {
                "Hide sidebar"
            })
            .aria_expanded(!self.sidebar_away())
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon!("sidebar", theme.t2))
            .children(crate::icons::state_glyph(crate::State::Waiting, theme).filter(|_| waits).map(|mark| {
                mark.debug_selector(|| "state-toggle".into()).absolute().top(px(-1.)).right(px(-3.))
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
    }

    pub fn sidebar_top(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        top_strip(t.line)
            .pl(px(LIGHTS))
            .pr(px(10.))
            .gap(px(2.))
            .child(self.toggle(cx))
            .child(drag())
            .child(tool().child(icon!("clock", t.t2)))
    }

    fn tab(&self, i: usize, title: String, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let (hover, focus) = (t.hov, t.tint_s);
        let tabs = self.current_tabs();
        let active = tabs.map_or(0, |tabs| tabs.active) == i;
        // The thread alone is not a choice between tabs.
        let underline = active && tabs.is_some_and(|tabs| !tabs.other.is_empty());
        div()
            .id(("tab", i))
            .debug_selector(|| format!("tab-{i}"))
            .role(Role::Tab)
            .aria_label(title)
            .aria_selected(active)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.bg(focus))
            .relative()
            .flex()
            .flex_none()
            .min_w_0()
            .h_full()
            .items_center()
            .whitespace_nowrap()
            .gap(px(6.))
            .px(px(12.))
            .text_size(px(13.))
            .text_color(if active { t.t1 } else { t.t2 })
            .when(underline, |d| {
                d.child(
                    div()
                        .debug_selector(|| "tab-underline".into())
                        .absolute()
                        .left(px(12.))
                        .right(px(12.))
                        .bottom(px(-0.5))
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(t.t1),
                )
            })
            .on_click(cx.listener(move |s, _, _, cx| s.activate_tab(i, cx)))
    }

    fn thread_tab(&self, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let thread = self.thread();
        let koala = self.new_thread_view().is_some_and(|n| n.read(cx).koala);
        let title = thread.map_or(if koala { "New koala" } else { "New Thread" }, |thread| self.marks.name(thread));
        let run = self.run().is_some();
        let parents = thread.and_then(|selected| {
            std::iter::once(&self.data.as_ref()?.koala)
                .chain(self.project().into_iter().flat_map(|p| &p.threads))
                .find_map(|root| parents(root, selected))
        });
        self.tab(0, title.to_owned(), cx)
            .pr(px(14.))
            .max_w(relative(0.42))
            .children(parents.into_iter().flatten().enumerate().map(|(i, parent)| {
                let (name, key) = (self.marks.name(parent).to_owned(), parent.key());
                div()
                    .flex()
                    .min_w_0()
                    .max_w(relative(0.35))
                    .gap(px(6.))
                    .text_color(t.t3)
                    .child(
                        div()
                            .id(("parent", i))
                            .debug_selector(move || format!("parent-{i}"))
                            .role(Role::Button)
                            .aria_label(format!("Open {name}"))
                            .min_w_0()
                            .truncate()
                            .hover(|s| s.underline())
                            .child(name)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                s.select(key.clone(), cx);
                            })),
                    )
                    .child(div().flex_none().child("›"))
            }))
            .when_some(thread.filter(|s| !run && !s.head.agent.is_empty()), |bar, s| {
                bar.child(div().mr(px(3.)).child(agent_icon(&s.head.agent, 14., t)))
            })
            .child(div().debug_selector(|| format!("tab-{title}")).min_w_0().truncate().child(title.to_owned()))
            .when_some(thread.filter(|s| !s.head.agent.is_empty()), |bar, s| {
                bar.child(
                    div()
                        .ml(px(-2.))
                        .text_size(px(12.))
                        .text_color(t.t3)
                        .flex_none()
                        .child(format!("· {}", if run { "koala" } else { &s.head.agent })),
                )
            })
    }

    fn other_tab(&self, i: usize, tab: &Tab, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let hover = t.line2;
        let icon = match tab {
            Tab::File(_) => Some(icon!("file", t.t3)),
            Tab::Diff(_) | Tab::Uncommitted(_) | Tab::Committed(_) => Some(icon!("split", t.t3)),
            Tab::Shell(_) => Some(icon!("term", t.t3)),
            Tab::Job(_) => None,
            Tab::Note(_) => Some(icon!("note", t.t3)),
            Tab::Review => Some(icon!("review", t.t3)),
            Tab::Preview(_) => Some(icon!("globe", t.t3)),
        };
        let kind = match tab {
            Tab::Diff(_) => Some("· diff"),
            Tab::Uncommitted(_) => Some("· uncommitted"),
            Tab::Committed(_) => Some("· committed"),
            _ => None,
        };
        let label = self.tab_label(tab, cx);
        let name = match kind {
            Some(kind) => format!("{label} {kind}"),
            None => label.clone(),
        };
        self.tab(i, name.clone(), cx)
            .max_w(relative(1.))
            .child(match icon {
                Some(icon) => icon.size(px(13.)).into_any_element(),
                None => {
                    // A job reads as its state: ● running · ✓ passed · ✕ failed, as `mallee jobs` last said.
                    let job = self.job_row(&label, cx);
                    div()
                        .flex_none()
                        .text_size(px(10.))
                        .text_color(job.as_ref().map_or(t.t3, |j| j.color(t)))
                        .child(job.as_ref().map_or("○", |j| j.symbol()))
                        .into_any_element()
                }
            })
            .child(div().min_w_0().max_w(px(180.)).truncate().child(label.clone()))
            .when_some(
                matches!(tab, Tab::Job(_)).then(|| self.job_row(&label, cx)?.port).flatten(),
                |d, port| d.child(div().ml(px(-2.)).flex_none().text_size(px(12.)).text_color(t.t3).child(format!(":{port}"))),
            )
            .when_some(kind, |d, kind| {
                d.child(
                    div()
                        .ml(px(-2.))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(t.t3)
                        .child(kind),
                )
            })
            .when(self.active_tab() == Some(tab), |d| {
                d.child(
                    div()
                        .id("close-tab")
                        .debug_selector(|| "close-tab".into())
                        .role(Role::Button)
                        .aria_label(format!("Close {name}"))
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.bg(hover))
                        .hover(move |s| s.bg(hover))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .ml(px(-2.))
                        .mr(px(-4.))
                        .rounded(px(4.))
                        .child(icon!("x", t.t2).size(px(10.)))
                        .on_click(cx.listener(|s, _, _, cx| {
                            cx.stop_propagation();
                            s.close_tab(cx);
                        })),
                )
            })
    }

    fn add_tab(&self, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let (hover, focus) = (t.hov, t.tint_s);
        let open = self.adding_tab.is_some() && self.adding_tab == self.selected;
        tool()
            .id("add-tab")
            .relative()
            .debug_selector(|| "add-tab".into())
            .w(px(33.))
            .flex_none()
            .role(Role::Button)
            .aria_label("New tab")
            .aria_expanded(open)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.bg(focus))
            .child(icon!("plus", t.t3).size(px(13.)))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.adding_tab = if open { None } else { s.selected.clone() };
                cx.notify();
            }))
            .when(open, |d| {
                // ponytail: Note and Design join when their pickers exist; a preview opens from its port in the jobs menu.
                let choices = [
                    (
                        "Terminal",
                        self.current_tabs().map_or(Tab::Shell(1), |tabs| tabs.next_shell()),
                        icon!("term", t.t2),
                    ),
                    ("Review", Tab::Review, icon!("review", t.t2)),
                ];
                let menu = div()
                    .id("new-tab-menu")
                    .role(Role::Menu)
                    .w(px(174.))
                    .p(px(5.))
                    .rounded(px(8.))
                    .bg(t.pop)
                    .shadow_lg()
                    .border_1()
                    .border_color(t.line2)
                    .occlude()
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            s.adding_tab = None;
                            cx.notify();
                        }),
                    )
                    .children(choices.into_iter().map(|(label, tab, icon)| {
                        div()
                            .id(label)
                            .debug_selector(|| format!("add-{label}"))
                            .role(Role::MenuItem)
                            .aria_label(label)
                            .focusable()
                            .tab_stop(true)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .focus_visible(move |s| s.bg(focus))
                            .child(icon)
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                s.open_tab(tab.clone(), cx);
                            }))
                    }));
                d.capture_key_down(cx.listener(|s, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        s.adding_tab = None;
                        cx.notify();
                    }
                }))
                .child(div().absolute().left_0().top(px(30.)).child(deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(menu),
                )))
            })
    }

    pub fn title_bar(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let away = self.sidebar_away();
        if let Some(tabs) = self.selected.as_ref().and_then(|k| self.tabs.get_mut(k)) {
            tabs.resize(window.viewport_size().width, away);
        }
        let on = |kind: fn(&crate::relay::Page) -> bool| self.page.as_ref().is_some_and(kind);
        let (team, factory) = (on(|p| matches!(p, crate::relay::Page::Team(_))), on(|p| matches!(p, crate::relay::Page::Factory(_))));
        let first = self.new_thread.is_some() && self.project().is_none() && !team;
        let bar = top_strip(t.line)
            .pl(px(if away { LIGHTS } else { 8. }))
            .pr(px(14.))
            .when(away, |bar| bar.child(self.toggle(cx)));
        if self.machines.is_some() {
            let title = div().pl(px(12.)).text_size(px(13.)).child("Machines");
            return bar.child(title).child(drag()).children(window_controls(window, t));
        }
        let page = self.page.as_ref().map(|p| p.title(cx));
        let paged = page.is_some();
        let tabs = self.current_tabs().filter(|tabs| !paged && !tabs.other.is_empty());
        bar
            .child(
                div()
                    .id("tabs")
                    .role(Role::TabList)
                    .aria_label("Thread tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .map(|bar| match page {
                        // A project's workflows: where the page is, in grey before its own name.
                        Some(title) => {
                            let (above, last) = title.rsplit_once(" › ").filter(|_| factory).map_or((None, title.as_str()), |(a, l)| (Some(format!("{a} ›")), l));
                            bar.child(self.tab(0, title.clone(), cx).children(above.map(|a| div().text_color(t.t3).child(a))).child(last.to_owned()))
                        }
                        None => bar.child(self.thread_tab(cx)),
                    })
                    .when_some(tabs, |bar, tabs| {
                        bar.child(
                            div()
                                .id("open-tabs")
                                .h_full()
                                .min_w_0()
                                .flex()
                                .border_l_1()
                                .border_color(t.line)
                                .overflow_x_scroll()
                                .track_scroll(&tabs.scroll)
                                .children(
                                    tabs.other
                                        .iter()
                                        .enumerate()
                                        .map(|(i, tab)| self.other_tab(i + 1, tab, cx)),
                                ),
                        )
                    })
                    .when(!paged && self.selected.is_some(), |bar| bar.child(self.add_tab(cx)))
                    .child(drag()),
            )
            // Nothing to share on a project's workflows, nor on the first page, which has nothing beside it either.
            .when(!factory && !first, |bar| {
                let share = div()
                    .debug_selector(|| "share".into())
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(8.))
                    .mr(px(4.))
                    .text_size(px(13.))
                    .text_color(t.t2)
                    .child(icon!("share", t.t2).size(px(14.)))
                    .child("Share");
                bar.child(self.share_button(share, cx)).child(self.panel_toggle(cx))
            })
            .children(window_controls(window, t))
    }

    /// The title bar while Notes is open: where its page is, and what can be done there.
    pub fn notes_bar(&self, view: &gpui::Entity<crate::notes::NotesView>, window: &Window, cx: &mut Context<Self>) -> Div {
        let (crumbs, actions) = view.update(cx, |v, cx| (v.crumbs(cx), v.actions(cx)));
        self.place_bar(crumbs, actions, window, cx)
    }

    /// The title bar while Designs is open: which design, whose, and what can be done with it.
    pub fn designs_bar(&self, view: &gpui::Entity<crate::designs::DesignsView>, window: &Window, cx: &mut Context<Self>) -> Div {
        let (crumbs, actions) = view.update(cx, |v, cx| (v.crumbs(cx), v.actions(cx)));
        let view = view.clone();
        // Its buttons take the keyboard with a click: Esc and the canvas's own keys go on working.
        self.place_bar(crumbs, actions, window, cx)
            .on_key_down(move |e, window, cx| view.update(cx, |v, cx| v.key_down(e, window, cx)))
    }

    fn place_bar(&self, crumbs: Div, actions: Div, window: &Window, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        top_strip(t.line)
            .pl(px(if self.hidden { LIGHTS } else { 20. }))
            .pr(px(14.))
            .when(self.hidden, |bar| bar.child(self.toggle(cx)))
            .child(crumbs)
            .child(drag())
            .child(actions)
            .children(window_controls(window, t))
    }

    fn panel_toggle(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let (hover, focus) = (t.hov, t.tint_s);
        let open = self.panel.is_some();
        tool()
            .id("panel-toggle")
            .debug_selector(|| "panel-toggle".into())
            .role(Role::Button)
            .aria_label(if open { "Hide right sidebar" } else { "Show right sidebar" })
            .aria_expanded(open)
            .focusable()
            .tab_stop(true)
            .focus_visible(move |r| r.bg(focus))
            .cursor_pointer()
            .hover(move |r| r.bg(hover))
            .when(open, |r| r.bg(t.sel))
            .child(icon!("inspector", if open { t.t1 } else { t.t2 }))
            // Opening leaves the keyboard where it was: the next words typed are not lost, nor Enter taken by this.
            .when(!open, |r| r.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default()))
            .on_click(cx.listener(|shell, _, window, cx| shell.press_panel(!window.last_input_was_keyboard(), window, cx)))
    }

    /// Whether the sidebar is not shown: hidden, or the right one has its place in a window too narrow for both.
    pub fn sidebar_away(&self) -> bool {
        self.hidden || self.narrow && self.panel_shows()
    }

    /// Notes, Designs, Machines and a project's Factory have the window's width: an open right sidebar waits behind them.
    pub(crate) fn whole_width(&self) -> bool {
        self.in_notes || self.in_designs || self.machines.is_some() || matches!(self.page, Some(crate::relay::Page::Factory(_)))
    }

    fn panel_shows(&self) -> bool {
        self.panel.is_some() && !self.whole_width()
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.hidden = !self.sidebar_away();
        if self.narrow && !self.hidden && self.panel_shows() {
            self.panel = None;
        }
        cx.notify();
    }

    fn active_document(&self) -> Option<&gpui::Entity<crate::ThreadView>> {
        self.document
            .as_ref()
            .filter(|_| self.active_tab().is_none())
    }

    pub fn status_bar(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let thread = self.thread();
        let name = self.status_project().map_or("", |p| p.name());
        let remote = thread.and_then(|s| s.remote.as_ref());
        let tree = self.tree.as_ref();
        let branch = remote
            .map(|s| s.branch.as_str())
            .or_else(|| tree.map(|w| w.branch.as_str()));
        let folder = match branch {
            Some(b) if !b.is_empty() => format!("{name} / {b}"),
            _ => name.into(),
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(36.))
            .border_t_1()
            .border_color(t.line)
            .pl(px(21.))
            .pr(px(10.))
            .gap(px(5.))
            .text_size(px(13.))
            .text_color(t.t2)
            .when(!folder.is_empty(), |bar| {
                bar.child(icon!("folder", t.t2).size(px(13.))).child(div().min_w_0().truncate().child(folder))
            })
            .when_some(tree.filter(|w| w.added + w.deleted > 0), |bar, w| {
                bar.child(
                    div()
                        .flex_none()
                        .ml(px(6.))
                        .text_color(t.addt)
                        .child(format!("+{}", w.added)),
                )
                .child(div().flex_none().text_color(t.delt).child(format!("−{}", w.deleted)))
            })
            .child(div().flex_1())
            .children(self.job_list.clone())
            .child(
                if remote.is_some() {
                    icon!("server", t.t2)
                } else {
                    icon!("laptop", t.t2)
                }
                .size(px(13.)),
            )
            .child(
                div()
                    .flex_none()
                    .child(remote.map_or_else(|| mallee::places::this_host().into(), |s| s.machine.clone())),
            )
            .when_some(self.run(), |bar, run| {
                bar.child(icon!("stack", t.t2).size(px(13.)).ml(px(13.))).child(run.setup.workflow.title.clone())
            })
            .when_some(thread.filter(|_| self.run().is_none()), |bar, s| {
                let agent = agent_label(&s.head.agent, &s.head.model);
                // The catalog polls every few seconds; an open thread's composer watches its pane live.
                let compose = self.document.as_ref().map(|doc| &doc.read(cx).compose);
                let state = compose
                    .filter(|c| !c.replaced && c.pane.is_some())
                    .map_or(s.state, |c| c.state);
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .ml(px(13.))
                        .gap(px(5.))
                        .min_w_0()
                        .child(agent_icon(&s.head.agent, 14., t))
                        .children(state_glyph(state, t))
                        .child(div().min_w_0().truncate().child(agent)),
                )
            })
            .when_some(self.active_document(), |bar, doc| {
                let compose = &doc.read(cx).compose;
                let stop = compose.working() || compose.waits();
                if compose.replaced || (compose.asking() && !stop) {
                    return bar;
                }
                let target = doc.entity_id();
                let hover = t.line2;
                bar.child(
                    tool()
                        .id("send-or-stop")
                        .debug_selector(|| "send-or-stop".into())
                        .role(Role::Button)
                        .aria_label(if stop { "Stop agent" } else { "Send" })
                        .cursor_pointer()
                        .ml(px(9.))
                        .w(px(24.))
                        .bg(t.sel)
                        .hover(move |s| s.bg(hover))
                        .when(stop, |b| {
                            b.child(div().size(px(9.)).rounded(px(2.)).bg(t.t1))
                        })
                        .when(!stop, |b| b.child(icon!("send", t.t1)))
                        .on_click(cx.listener(move |shell, click: &gpui::ClickEvent, _, cx| {
                            if let Some(doc) = shell
                                .active_document()
                                .filter(|doc| doc.entity_id() == target)
                            {
                                doc.update(cx, |v, cx| {
                                    // The second click of two on Send is not a Stop.
                                    if stop && (v.compose.working() || v.compose.waits() && click.click_count() < 2) {
                                        v.stop(cx);
                                    } else if !stop && !v.compose.working() && !v.compose.asking() {
                                        v.submit(cx);
                                    }
                                });
                            }
                        })),
                )
            })
    }
}

#[test]
fn status_uses_the_tui_model_name_and_skips_empty_parts() {
    assert_eq!(
        agent_label("claude", "anthropic/claude-haiku-5-5"),
        "claude · haiku 5.5"
    );
    assert_eq!(agent_label("", "openai/gpt-6.3"), "gpt-6.3");
    assert_eq!(agent_label("codex", ""), "codex");
    assert!(agent_label("", "").is_empty());
}

#[test]
fn the_thread_and_plus_stay_put_as_the_active_tab_scrolls_into_view() {
    let mut app = gpui::TestAppContext::single();
    app.set_global(Theme::dark());
    let (shell, cx) = app.add_window_view(|_, _| Shell {
        selected: Some(crate::ThreadKey::Pane("test".into())),
        hidden: true,
        ..Default::default()
    });
    cx.simulate_resize(gpui::size(px(640.), px(400.)));
    let pin = cx.debug_bounds("tab-0").unwrap();
    assert!(cx.debug_bounds("tab-underline").is_none());
    let add = cx.debug_bounds("add-tab").unwrap();
    cx.simulate_click(add.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-Terminal").is_some());
    assert!(cx.debug_bounds("add-Terminal").unwrap().top() >= add.bottom());
    cx.simulate_click(add.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-Terminal").is_none());
    assert!(shell.read_with(cx, |s, _| s.active_tab().is_none()));
    cx.simulate_click(add.center(), Default::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-Terminal").is_none());
    // The menu belongs to the thread it was opened on.
    cx.simulate_click(add.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-Terminal").is_some());
    shell.update(cx, |s, cx| {
        s.selected = Some(crate::ThreadKey::Pane("other".into()));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-Terminal").is_none());
    shell.update(cx, |s, cx| {
        s.selected = Some(crate::ThreadKey::Pane("test".into()));
        s.adding_tab = None;
        cx.notify();
    });
    cx.run_until_parked();
    shell.update(cx, |s, cx| {
        for i in 1..=10 {
            s.open_tab(Tab::Note(format!("plan/progress-{i}")), cx);
        }
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("tab-underline").is_some());
    let plus = cx.debug_bounds("add-tab").unwrap();
    assert_eq!(cx.debug_bounds("tab-0"), Some(pin));
    assert!(
        shell.read_with(cx, |s, _| s.current_tabs().unwrap().scroll.offset().x
            < px(0.))
    );
    let close = cx.debug_bounds("close-tab").unwrap();
    assert!(close.right() <= plus.left() && close.left() > pin.right());
    cx.simulate_click(close.center(), Default::default());
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(cx, |s, _| s.current_tabs().unwrap().active),
        9
    );
    shell.update(cx, |s, cx| s.activate_tab(1, cx));
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("add-tab"), Some(plus));
    assert_eq!(cx.debug_bounds("tab-0"), Some(pin));
    assert!(cx.debug_bounds("tab-1").unwrap().left() >= pin.right());

    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    shell.update(cx, |s, cx| s.activate_tab(9, cx));
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(px(640.), px(400.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("close-tab").unwrap().right() <= plus.left());
    shell.update(cx, |s, cx| {
        s.hidden = false;
        s.open_tab(
            Tab::Diff("very-long-filename-that-needs-truncation.rs".into()),
            cx,
        );
    });
    cx.run_until_parked();
    let close = cx.debug_bounds("close-tab").unwrap();
    assert!(close.right() <= cx.debug_bounds("add-tab").unwrap().left());
    assert!(close.left() >= cx.debug_bounds("tab-0").unwrap().right());

    let scroll = shell.read_with(cx, |s, _| s.current_tabs().unwrap().scroll.clone());
    scroll.set_offset(Default::default());
    shell.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(scroll.offset().x, px(0.));
    assert!(cx.debug_bounds("tab-1").unwrap().left() >= cx.debug_bounds("tab-0").unwrap().right());
}

#[test]
fn a_narrow_window_shows_one_sidebar_at_a_time_and_their_buttons_leave_the_keyboard_alone() {
    let mut app = gpui::TestAppContext::single();
    app.set_global(Theme::dark());
    let (shell, cx) = app.add_window_view(|_, _| Shell { selected: Some(crate::ThreadKey::Pane("test".into())), ..Default::default() });
    let typing = cx.update(|_, cx| cx.focus_handle());
    cx.update(|window, cx| window.focus(&typing, cx));
    cx.simulate_resize(gpui::size(px(760.), px(600.)));
    cx.run_until_parked();
    let press = |cx: &mut gpui::VisualTestContext, name: &'static str| {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("missing {name}")).center();
        cx.simulate_click(at, Default::default());
        cx.run_until_parked();
    };
    let shown = |cx: &mut gpui::VisualTestContext| shell.read_with(cx, |s, _| (!s.sidebar_away(), s.panel.is_some()));
    assert_eq!(shown(cx), (true, false));
    press(cx, "panel-toggle");
    assert_eq!(shown(cx), (false, true));
    assert!(cx.debug_bounds("checkout-panel").unwrap().left() >= px(440.));
    press(cx, "sidebar-toggle");
    assert_eq!(shown(cx), (true, false), "asked for, it takes the place back");
    press(cx, "panel-toggle");
    press(cx, "panel-toggle");
    assert_eq!(shown(cx), (true, false), "back when the right one closes");
    cx.update(|window, cx| window.focus(&typing, cx));
    press(cx, "panel-toggle");
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.run_until_parked();
    assert_eq!(shown(cx), (true, true), "with room, both");
    assert!(cx.update(|window, _| typing.is_focused(window)));
}
