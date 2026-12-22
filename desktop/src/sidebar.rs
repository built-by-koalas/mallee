use crate::{
    Shell, Theme,
    catalog::{Catalog, Day, Project, State, Thread, ThreadKey},
    icons::{agent_icon, koala_row, state_glyph},
    machines::At,
};
use gpui::{
    Bounds, Context, Div, FontWeight, MouseButton, MouseDownEvent, Role, ScrollHandle, Stateful,
    canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};
use mallee::kept::{self, ListOptions, Place, Sort};

pub(crate) mod menu;
pub(crate) mod worktrees;
pub(crate) use menu::{Menu, OptionsMenu, Prompt};
pub(crate) use worktrees::Worktrees;

/// What this machine keeps about threads, as `mallee::kept` reads it: read again after each change.
#[derive(Default)]
pub(crate) struct Marks {
    pub pinned: Vec<String>,
    pub archived: Vec<String>,
    pub muted: Vec<String>,
    pub sections: Vec<(String, String)>,
    pub hidden: Vec<(String, String)>,
    pub names: Vec<(String, String)>,
    pub options: ListOptions,
}

impl Marks {
    pub fn read() -> Self {
        Self {
            pinned: kept::ids("pinned"),
            archived: kept::ids("archived"),
            muted: kept::ids("muted"),
            sections: kept::values("sections"),
            hidden: kept::values("hidden"),
            names: kept::values("names"),
            options: ListOptions::read(),
        }
    }

    fn has(list: &[String], t: &Thread) -> bool {
        !t.head.id.is_empty() && list.contains(&t.head.id)
    }

    pub fn pinned(&self, t: &Thread) -> bool {
        Self::has(&self.pinned, t)
    }

    pub fn muted(&self, t: &Thread) -> bool {
        Self::has(&self.muted, t)
    }

    pub fn section(&self, t: &Thread) -> Option<&str> {
        let id = &t.head.id;
        (!id.is_empty()).then(|| self.sections.iter().find(|(i, _)| i == id).map(|(_, s)| s.as_str()))?
    }

    pub fn name<'a>(&'a self, t: &'a Thread) -> &'a str {
        let id = &t.head.id;
        self.names
            .iter()
            .find(|(i, _)| !id.is_empty() && i == id)
            .map_or(t.title(), |(_, n)| n.as_str())
    }

    /// Hidden until it replies, and it hasn't yet: still working or not written to since, not asking.
    pub fn hidden(&self, t: &Thread) -> bool {
        let (working, waiting) = (t.state == State::Working, t.activity() == State::Waiting);
        !t.head.id.is_empty()
            && kept::still_hidden(&self.hidden, &t.head.id, t.head.conv.active, working, waiting)
    }

    /// Hidden, for good or until it replies.
    pub fn put_away(&self, t: &Thread) -> bool {
        Self::has(&self.archived, t) || self.hidden(t)
    }

    /// Hidden threads that replied or asked come off the list kept, so their next turn doesn't hide them again.
    pub fn take_back(&mut self, data: &Catalog) {
        let back = |id: &String| {
            let (mut seen, mut hidden) = (false, false);
            data.each(&mut |t| {
                if t.head.id == *id {
                    (seen, hidden) = (true, hidden || self.hidden(t));
                }
            });
            seen && !hidden
        };
        let ids: Vec<_> = self.hidden.iter().map(|(id, _)| id).filter(|id| back(id)).cloned().collect();
        for id in ids {
            if let Ok(left) = kept::set_value("hidden", &id, None) {
                self.hidden = left;
            }
        }
    }

    /// Each root in its one home: Pinned, a section, its day, Earlier, Hidden or Archived.
    pub fn groups<'a>(&self, roots: Vec<Listed<'a>>) -> Groups<'a> {
        let mut g = Groups::default();
        for l in roots {
            let t = l.thread;
            if Self::has(&self.archived, t) {
                g.archived.push(l);
            } else if self.hidden(t) {
                g.hidden.push(l);
            } else if self.pinned(t) {
                g.pinned.push(l);
            } else if let Some(name) = self.section(t) {
                match g.sections.iter_mut().find(|(n, _)| n == name) {
                    Some((_, rows)) => rows.push(l),
                    None => g.sections.push((name.to_owned(), vec![l])),
                }
            } else {
                match t.day {
                    Day::Today => g.today.push(l),
                    Day::Yesterday => g.yesterday.push(l),
                    Day::Earlier => g.earlier.push(l),
                }
            }
        }
        // Sections in the order you gave them: as they first appear in the list kept.
        g.sections
            .sort_by_key(|(name, _)| self.sections.iter().position(|(_, n)| n == name));
        g
    }
}

/// A root thread in the list, with its project's name when the list holds every project's.
#[derive(Clone, Copy)]
pub(crate) struct Listed<'a> {
    pub thread: &'a Thread,
    pub project: Option<&'a str>,
    /// A sub's, where its worktree is shown without it.
    pub parent: Option<&'a str>,
}

#[derive(Default)]
pub(crate) struct Groups<'a> {
    pub pinned: Vec<Listed<'a>>,
    pub sections: Vec<(String, Vec<Listed<'a>>)>,
    pub today: Vec<Listed<'a>>,
    pub yesterday: Vec<Listed<'a>>,
    pub earlier: Vec<Listed<'a>>,
    pub hidden: Vec<Listed<'a>>,
    pub archived: Vec<Listed<'a>>,
}

/// "now", "8m", "5h", "2d": how long ago.
fn ago(at: i64, now: i64) -> String {
    match (now - at).max(0) {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// How a row is drawn: koala's tree, the ungrouped list's project name, a sub's parent that is not shown, a dim
/// row hidden until it replies.
#[derive(Clone, Copy)]
struct Look<'a> {
    koala: bool,
    project: Option<&'a str>,
    parent: Option<&'a str>,
    hidden: bool,
}

pub(crate) fn row() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(28.))
        .px(px(12.))
        .gap(px(8.))
}

fn label(text: &str) -> Div {
    div().min_w_0().flex_1().truncate().child(text.to_owned())
}

fn heading(text: &'static str, t: &Theme) -> Div {
    div()
        .pt(px(16.))
        .pb(px(7.))
        .pl(px(11.))
        .text_color(t.t3)
        .child(text)
}

pub(crate) fn button(row: Div, id: String, name: &str, selected: bool, t: &Theme) -> Stateful<Div> {
    let hover = t.hov;
    let focus = t.tint_s;
    row.id(id)
        .debug_selector(|| name.to_owned())
        .role(Role::Button)
        .aria_label(name.to_owned())
        .aria_selected(selected)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(move |r| r.bg(focus))
        .when(selected, |r| r.bg(t.sel))
        .when(!selected, |r| r.hover(move |s| s.bg(hover)))
}

fn disclosure(name: &str, expanded: bool, t: &Theme) -> Stateful<Div> {
    let arrow = if expanded {
        icon!("down", t.t2)
    } else {
        icon!("chev", t.t2)
    };
    button(row().pl(px(32.)), name.into(), name, false, t)
        .text_color(t.t2)
        .aria_expanded(expanded)
        .child(label(name))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_center()
                .w(px(12.))
                .child(arrow.size(px(13.))),
        )
}

fn guide(x: f32, t: &Theme) -> Div {
    div()
        .absolute()
        .left(px(x))
        .top_0()
        .bottom_0()
        .w(px(1.))
        .bg(t.line2)
}

fn scroll_hint(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let max = scroll.max_offset().y;
            if max <= px(0.) {
                return;
            }
            let t = cx.global::<Theme>();
            let bounds = scroll.bounds();
            let top = -scroll.offset().y;
            if top < max {
                let fade = linear_gradient(
                    180.,
                    linear_color_stop(t.side.opacity(0.), 0.),
                    linear_color_stop(t.side, 0.7),
                );
                let origin = point(bounds.left(), bounds.bottom() - px(28.));
                window.paint_quad(fill(
                    Bounds::new(origin, size(bounds.size.width, px(28.))),
                    fade,
                ));
            }
            let height = px(64.).min(bounds.size.height);
            let y = bounds.top() + (bounds.size.height - height) * (top / max);
            let thumb = Bounds::new(point(bounds.right() - px(3.), y), size(px(2.), height));
            window.paint_quad(fill(thumb, t.line2));
        },
    )
    .absolute()
    .size_full()
}

fn meta(text: String, t: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(px(12.))
        .text_color(t.t3)
        .child(text)
}

/// A small grey label over a group of threads: Pinned, a section, Today, Yesterday.
fn day_label(text: &str, left: f32, t: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(24.))
        .pt(px(4.))
        .pl(px(left))
        .pr(px(12.))
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(t.t3)
        .debug_selector(|| format!("label-{text}"))
        .child(label(text))
}

impl Shell {
    fn project_row(&self, i: usize, project: &Project, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let expanded = i == self.project && !self.project_folded;
        let folder = button(row().group("project"), format!("project-{i}"), project.name(), false, t)
            .aria_expanded(expanded)
            .child(icon!("folder", t.t2))
            .child(label(project.name()))
            .child(self.factory_button(i, cx))
            .when(!expanded, |r| {
                let state = project.activity();
                r.child(meta(project.threads.len().to_string(), t))
                    .when(state >= State::Working, |r| {
                        r.children(state_glyph(state, t))
                    })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.project_folded = expanded;
                if this.project == i {
                    cx.notify();
                } else {
                    this.project = i;
                    (this.in_notes, this.page, this.machines) = (false, None, None);
                    this.leave_designs(cx);
                    this.earlier = false;
                    this.hidden_open = false;
                    this.archived_open = false;
                    this.selected = None;
                    this.open_selected(cx);
                    this.focus_preview(cx);
                }
            }));
        div().child(folder).when(expanded, |d| {
            d.child(self.project_threads(project, cx))
        })
    }

    pub(crate) fn unread(&self, thread: &Thread, key: &ThreadKey) -> bool {
        if thread.state != State::Done
            || self.selected.as_ref() == Some(key) && self.thread_shows()
            || self.marks.muted(thread)
        {
            return false;
        }
        if self.finished.contains(key) {
            return true;
        }
        let active = thread.head.conv.active;
        match self.read.get(key) {
            Some(&seen) => active > seen,
            None => {
                active > self.opened_at
                    || self.data.as_ref().is_some_and(|d| d.unread.contains_key(key))
            }
        }
    }

    fn thread_row(&self, thread: &Thread, depth: usize, look: Look, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let options = self.marks.options;
        let key = thread.key();
        let root = look.koala && depth == 0;
        let away = self.in_notes || self.in_designs || self.page.is_some() || self.machines.is_some();
        let selected = !away && self.selected.as_ref() == Some(&key)
            || root && self.new_thread_view().is_some_and(|n| n.read(cx).koala);
        let folded = !thread.subs.is_empty() && self.folded.contains(&key);
        let title = if root { "koala" } else { self.marks.name(thread) };
        let unread = self.unread(thread, &key);
        let gutter = if look.koala {
            20.
        } else if look.project.is_some() {
            14.
        } else {
            24.
        };
        let left = if root {
            12.
        } else {
            gutter + 8. + 16. * depth as f32
        };
        let state = if folded {
            thread.activity()
        } else {
            thread.state
        };
        let quiet = state == State::Done || state == State::Idle && thread.day >= Day::Yesterday;
        let parent = look.parent.filter(|_| depth == 0);
        let mut name = label(&parent.map_or(title.to_owned(), |p| format!("{p} › {title}")))
            .when(unread, |l| {
                l.font_weight(FontWeight::SEMIBOLD)
                    .debug_selector(|| format!("unread-{title}"))
            })
            .when(!selected && !unread && !root && quiet, |l| {
                l.text_color(t.t2)
            })
            .when(look.hidden && !selected, |l| l.text_color(t.t3));
        let place = match options.place {
            Place::Selected => selected,
            Place::Every => true,
            Place::Never => false,
        };
        if place && !root {
            name = div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(name.flex_none())
                .child(meta(thread.place(), t).line_height(px(14.)).truncate());
        }
        let icon = if root {
            let on_screen = !self.sidebar_away() && -self.sidebar_scroll.offset().y < px(40.);
            Some(koala_row(16., thread.state == State::Working, on_screen, cx.reduce_motion(), t))
        } else {
            options.logo.then(|| agent_icon(&thread.head.agent, 14., t))
        };
        let badge = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .children(icon)
            .when(!root, |badge| {
                // Logo, gap and state slot, so idle titles line up with their siblings.
                badge
                    .w(px(if options.logo { 25. } else { 9. }))
                    .debug_selector(|| format!("badge-{title}"))
                    .children(
                        state_glyph(state, t)
                            .map(|g| g.w(px(9.)).debug_selector(|| format!("state-{title}"))),
                    )
            });
        let ringed = self.menu.as_ref().is_some_and(|m| m.ringed(&key));
        let tint = t.tint;
        let mut line = button(
            row()
                .relative()
                .pl(px(left))
                .when(!root, |r| r.gap(px(4.)))
                .when(place && !root, |r| r.h(px(44.))),
            // Koala's sub can be on a narrowed list too.
            format!("{}thread-{key:?}", if look.koala { "koala-" } else { "" }),
            title,
            selected,
            t,
        )
        .children((0..depth).map(|n| guide(gutter + n as f32 * 16., t)))
        .when(!root, |r| {
            let suffix = if unread { ", unread" } else { "" };
            r.aria_label(format!("{title}, {}{suffix}", thread.head.agent))
        })
        .children(self.spot(title))
        .child(badge)
        .child(name)
        .when(folded && options.sub_count && !root, |r| {
            r.child(meta(thread.subs.len().to_string(), t))
        })
        .when(!root && self.marks.muted(thread), |r| {
            r.child(
                icon!("bellslash", t.t3)
                    .size(px(10.))
                    .debug_selector(|| format!("muted-{title}")),
            )
        })
        .when(look.hidden, |r| r.child(meta("until reply".into(), t)))
        .when(options.time && !root && !look.hidden, |r| {
            r.child(meta(ago(thread.head.conv.active, mallee::session::now()), t))
        })
        .when_some(look.project.filter(|_| depth == 0 && !look.hidden), |r, project| {
            r.child(meta(project.to_owned(), t))
        })
        // Koala's rollup sits at the right edge, under Inbox's.
        .when(root && state >= State::Working, |r| {
            r.children(
                state_glyph(state, t).map(|g| g.debug_selector(|| format!("state-{title}"))),
            )
        })
        .when(ringed, |r| {
            r.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(4.))
                    .right(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(tint)
                    .debug_selector(|| "ring".into()),
            )
        });
        if !root {
            let key = key.clone();
            let sub = depth > 0 || parent.is_some();
            line = line.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(key.clone(), sub, e.position, window, cx);
                }),
            );
        }
        if !thread.subs.is_empty() {
            let id = key.clone();
            let contains_selection = self
                .selected
                .as_ref()
                .is_some_and(|s| !selected && thread.find(s).is_some());
            let focus = t.tint_s;
            let chevron = if folded {
                icon!("chev", t.t3)
            } else {
                icon!("down", t.t3)
            };
            line = line.child(
                div()
                    .id("disclosure")
                    .debug_selector(|| format!("toggle-{title}"))
                    .role(Role::Button)
                    .aria_label(format!("Toggle subs of {title}"))
                    .aria_expanded(!folded)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |r| r.bg(focus))
                    .flex()
                    .items_center()
                    .justify_center()
                    .absolute()
                    .left(px(if root { 8. } else { left - 19. }))
                    .w(px(if root { 24. } else { 18. }))
                    .top_0()
                    .bottom_0()
                    .when(!root, |d| d.child(chevron.size(px(12.))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.folded.remove(&id) {
                            this.folded.insert(id.clone());
                            if contains_selection {
                                this.select(id.clone(), cx);
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        line = line.on_click(cx.listener(move |this, _, _, cx| {
            this.select(key.clone(), cx);
        }));
        div().flex_none().child(line).when(!folded, |rows| {
            rows.children(
                thread
                    .subs
                    .iter()
                    .map(|sub| self.thread_row(sub, depth + 1, look, cx)),
            )
        })
    }

    /// The roots of the open list: the project's, or every project's when not grouped.
    fn listed(&self) -> Vec<Listed<'_>> {
        if self.marks.options.by_project {
            let threads = self.project().into_iter().flat_map(|p| &p.threads);
            return threads.map(|thread| Listed { thread, project: None, parent: None }).collect();
        }
        let projects = self.data.iter().flat_map(|d| &d.projects);
        projects.flat_map(|p| p.threads.iter().map(|thread| Listed { thread, project: Some(p.name()), parent: None })).collect()
    }

    /// The roots in the order the list options ask for.
    fn sorted<'a>(&self, mut roots: Vec<Listed<'a>>) -> Vec<Listed<'a>> {
        match self.marks.options.sort {
            Sort::Started => roots.sort_by_key(|l| std::cmp::Reverse(l.thread.started)),
            // ponytail: Manual has no drag yet, so it keeps the activity order.
            Sort::Activity | Sort::Manual => roots.sort_by_key(|l| {
                (l.thread.day, std::cmp::Reverse(l.thread.head.conv.active))
            }),
        }
        roots
    }

    /// Pinned, your sections, Today, Yesterday, Earlier ›, Hidden ›, Archived ›, then New thread. One worktree's
    /// are few: they go without the labels.
    fn threads(&self, roots: Vec<Listed>, only: Option<&worktrees::Filter>, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let empty = roots.is_empty();
        let mut groups = self.marks.groups(self.sorted(roots));
        let ungrouped = only.is_none() && !self.marks.options.by_project;
        let inset = if ungrouped { 22. } else { 32. };
        let selected = self.selected.as_ref();
        let root = |l: &Listed, hidden: bool| {
            self.thread_row(l.thread, 0, Look { koala: false, project: l.project, parent: l.parent, hidden }, cx)
        };
        let mut list = div();
        if only.is_some() {
            let g = std::mem::take(&mut groups);
            let sections = g.sections.into_iter().flat_map(|(_, rows)| rows);
            let rows: Vec<_> = g.pinned.into_iter().chain(sections).chain(g.today).chain(g.yesterday).collect();
            list = list.children(rows.iter().map(|l| root(l, false)));
            (groups.earlier, groups.hidden, groups.archived) = (g.earlier, g.hidden, g.archived);
        }
        if !groups.pinned.is_empty() {
            list = list
                .child(day_label("Pinned", inset, t))
                .children(groups.pinned.iter().map(|l| root(l, false)));
        }
        for (name, rows) in &groups.sections {
            let folded = self.folded_sections.contains(name);
            let id = name.clone();
            let menu_for = name.clone();
            list = list.child(
                day_label(name, inset, t)
                    .id(format!("section-{name}"))
                    .debug_selector(|| format!("section-{name}"))
                    .role(Role::Button)
                    .aria_expanded(!folded)
                    .cursor_pointer()
                    .when(folded, |l| l.child(icon!("chev", t.t3).size(px(13.))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.folded_sections.remove(&id) {
                            this.folded_sections.insert(id.clone());
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_section_menu(menu_for.clone(), e.position, window, cx);
                        }),
                    ),
            );
            list = list.children(
                rows.iter()
                    .filter(|l| !folded || l.thread.stays(selected))
                    .map(|l| root(l, false)),
            );
        }
        for (name, rows) in [("Today", &groups.today), ("Yesterday", &groups.yesterday)] {
            if !rows.is_empty() {
                list = list
                    .child(day_label(name, inset, t))
                    .children(rows.iter().map(|l| root(l, false)));
            }
        }
        // Working, waiting and selected rows stay in sight under a folded Earlier, Hidden or Archived.
        let fold = |name: &str, open: fn(&mut Self) -> &mut bool, is_open: bool, rows: &[Listed], list: Div| {
            if rows.is_empty() {
                return list;
            }
            let toggle = disclosure(name, is_open, t).pl(px(inset)).on_click(cx.listener(move |this, _, _, cx| {
                let open = open(this);
                *open = !*open;
                cx.notify();
            }));
            list.child(toggle).children(
                rows.iter()
                    .filter(|l| is_open || l.thread.stays(selected))
                    .map(|l| root(l, name == "Hidden")),
            )
        };
        list = fold("Earlier", |s| &mut s.earlier, self.earlier, &groups.earlier, list);
        list = fold("Hidden", |s| &mut s.hidden_open, self.hidden_open, &groups.hidden, list);
        list = fold("Archived", |s| &mut s.archived_open, self.archived_open, &groups.archived, list);
        let new = self.new_thread_view().is_some_and(|n| !n.read(cx).koala);
        if empty && only.is_some() {
            let there = only.and_then(|f| self.there_words(&f.key));
            list = match there {
                Some(words) => list.child(div().debug_selector(|| "agents-there".into()).pl(px(inset)).pr(px(9.)).py(px(5.)).text_color(t.t2).child(words)),
                None => list.child(row().pl(px(inset)).text_color(t.t3).child("No threads here yet")),
            };
        }
        let words = match only.map(worktrees::new_thread_words) {
            Some(Err(why)) => return list.child(div().debug_selector(|| "no-new-thread".into()).pl(px(inset)).pr(px(9.)).py(px(5.)).text_color(t.t3).child(why)),
            Some(Ok(words)) => words,
            None => "New thread".into(),
        };
        list = list.child(
            button(row().pl(px(inset)), "new-thread".into(), &words, new, t)
                .text_color(if new { t.t1 } else { t.t2 })
                .child(label(&words))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.in_notes = false;
                    this.open_new_thread(false, "", cx);
                })),
        );
        list
    }

    /// The Projects header, or Threads when the list holds every project's, with the list options' icon.
    fn list_header(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let options = self.marks.options;
        let (narrowed, worktrees) = self.worktrees_icon(cx);
        let shown = options != ListOptions::default() || self.list_options.is_some() || narrowed;
        let hover = t.hov;
        let title = if options.by_project { "Projects" } else { "Threads" };
        heading(title, t)
            .group("list-header")
            .flex()
            .items_center()
            .pr(px(10.))
            .child(div().flex_1())
            .child(worktrees)
            .child(
                div()
                    .id("list-options")
                    .debug_selector(|| "list-options".into())
                    .role(Role::Button)
                    .aria_label("List options")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .rounded(px(5.))
                    .hover(move |s| s.bg(hover))
                    .when(self.list_options.is_some(), |d| d.bg(t.sel))
                    .when(!shown, |d| d.opacity(0.).group_hover("list-header", |s| s.opacity(1.)))
                    .children(self.spot("list-options"))
                    .child(icon!("sliders", if shown && options != ListOptions::default() { t.tint } else { t.t2 }).size(px(14.)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.toggle_list_options(e.position.y, window, cx);
                        }),
                    ),
            )
    }

    pub fn sidebar(&self, palette_key: String, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        // Read, and no project at all: the first page.
        let bare = self.data.as_ref().is_some_and(|d| d.projects.is_empty());
        div()
            .w(px(240.))
            .when(cfg!(target_os = "macos"), |bar| {
                bar.font_weight(FontWeight::LIGHT)
            })
            .flex_none()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::sidebar_key))
            .bg(t.side)
            .border_r_1()
            .border_color(t.line)
            .child(self.sidebar_top(cx))
            .children(self.org_row(row().h(px(37.)), cx))
            .child(
                div().when(bare, |head| head.child(row().h(px(37.)).text_color(t.t2).child(label("Local")))),
            )
            .child(
                button(row().mt(px(4.)), "sidebar-search".into(), "Search", false, t)
                    .child(icon!("search", t.t2))
                    .child(label("Search"))
                    .child(meta(palette_key, t))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx))),
            )
            .child(
                button(row(), "sidebar-inbox".into(), "Inbox", self.inbox.is_some(), t)
                    .debug_selector(|| "sidebar-inbox".into())
                    .child(icon!("inbox", t.t2))
                    .child(label("Inbox"))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_inbox(window, cx)))
                    .when(self.inbox_waits(), |r| {
                        r.children(
                            state_glyph(State::Waiting, t)
                                .map(|g| g.debug_selector(|| "state-inbox".into())),
                        )
                    }),
            )
            .child(
                div()
                    .id("sidebar")
                    .track_scroll(&self.sidebar_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(self.data.as_ref(), |list, data| {
                        let koala = Look { koala: true, project: None, parent: None, hidden: false };
                        let list = list
                            .child(
                                div()
                                    .pb(px(6.))
                                    .border_b_1()
                                    .border_color(t.line)
                                    .child(self.thread_row(&data.koala, 0, koala, cx)),
                            )
                            .children(self.team_rows(|words| heading(words, t), row, cx))
                            .child(self.list_header(cx))
                            .when(bare, |list| {
                                list.child(
                                    button(row(), "sidebar-open-folder".into(), "Open Folder…", false, t)
                                        .debug_selector(|| "sidebar-open-folder".into())
                                        .text_color(t.t2)
                                        .child(icon!("plus", t.t2).size(px(13.)))
                                        .child(label("Open Folder…"))
                                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::OpenFolder), cx)),
                                )
                            });
                        if self.marks.options.by_project {
                            list.children(
                                data.projects
                                    .iter()
                                    .enumerate()
                                    .map(|(i, p)| self.project_row(i, p, cx)),
                            )
                        } else if let Some(p) = self.project().filter(|_| self.worktree_filter().is_some()) {
                            list.child(self.project_threads(p, cx))
                        } else {
                            list.children(self.worktree_gone(cx)).child(self.threads(self.listed(), None, cx))
                        }
                    })
                    .when(self.data.is_none(), |list| {
                        list.child(row().text_color(t.t3).child("Reading conversations…"))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(t.line)
                    .py(px(4.))
                    .child(
                        button(row(), "sidebar-notes".into(), "Notes", self.in_notes, t)
                            .debug_selector(|| "sidebar-notes".into())
                            .child(icon!("note", t.t2))
                            .child(label("Notes"))
                            .map(|r| if bare {
                                r.opacity(0.55).child(meta("Needs folder".into(), t))
                            } else {
                                r.on_click(cx.listener(|this, _, _, cx| this.open_notes(cx)))
                            }),
                    )
                    .child(
                        button(row(), "sidebar-designs".into(), "Designs", self.in_designs, t)
                            .debug_selector(|| "sidebar-designs".into())
                            .child(icon!("design", t.t2))
                            .child(label("Designs"))
                            .map(|r| if bare {
                                r.opacity(0.55).child(meta("Needs folder".into(), t))
                            } else {
                                r.on_click(cx.listener(|this, _, _, cx| this.open_designs(cx)))
                            }),
                    )
                    .child(
                        button(row(), "sidebar-machines".into(), "Machines", self.machines.is_some(), t)
                            .child(icon!("server", t.t2))
                            .child("Machines")
                            .on_click(cx.listener(|this, _, _, cx| this.open_machines(At::List, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .border_t_1()
                    .border_color(t.line)
                    .child(self.account_row(row().h(px(37.)).flex_1().min_w_0(), cx))
                    .child(
                        button(row().h(px(37.)), "settings".into(), "Settings", false, t)
                            .debug_selector(|| "sidebar-settings".into())
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::OpenSettings), cx))
                            .child(icon!("gear", t.t3).size(px(14.))),
                    ),
            )
            .child(scroll_hint(self.sidebar_scroll.clone()))
    }
}

impl Shell {
    /// Records where an element was drawn, for a proof run to click it.
    #[cfg(all(debug_assertions, feature = "proof"))]
    fn spot(&self, name: &str) -> Option<gpui::AnyElement> {
        let (spots, name) = (self.proof_spots.clone(), name.to_owned());
        let record = move |bounds, _: &mut gpui::Window, _: &mut gpui::App| {
            spots.borrow_mut().insert(name, bounds);
        };
        Some(canvas(record, |_, _, _, _| {}).absolute().size_full().into_any_element())
    }

    #[cfg(not(all(debug_assertions, feature = "proof")))]
    fn spot(&self, _: &str) -> Option<gpui::AnyElement> {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests;
