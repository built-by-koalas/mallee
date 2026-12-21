//! The checkout's review read along its reading path: one stop at a time, the change around its line with the
//! findings on it, and a reply about a line sent to the thread's agent.
use crate::compose::input::{Field, Input};
use crate::{Theme, tabs::Tab, thread};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Role, SharedString, Task,
    Transformation, Window, anchored, deferred, div, prelude::*, px, radians,
};
use mallee::review::{Listed, Reviews, Row, State, Thread as Finding};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::PathBuf,
};

/// Words for the thread's agent, quoting the line they are about.
pub(crate) struct Reply(pub String);
/// The review was written to (a finding resolved): the panel reads it again.
pub(crate) struct Wrote;

impl EventEmitter<Reply> for ReviewView {}
impl EventEmitter<Wrote> for ReviewView {}
impl EventEmitter<Tab> for ReviewView {}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Base,
    More,
}

pub(crate) struct ReviewView {
    root: PathBuf,
    /// The review chosen under "Against …"; none is the checkout's own.
    slug: Option<String>,
    state: Option<Result<State, String>>,
    /// The reviews kept here, which the base picker offers.
    kept: Vec<Listed>,
    base: String,
    pub step: usize,
    /// Stops passed on the way to this one.
    pub seen: HashSet<usize>,
    pub split: bool,
    /// Each file's rows as the review has them, read when a stop first shows it.
    rows: HashMap<String, Result<Vec<Row>, String>>,
    /// The row a reply quotes, by its index in the stop's file; none is the stop's own line.
    line: Option<usize>,
    /// The reply quotes its line until × drops it.
    quoting: bool,
    reply: Input,
    focus: FocusHandle,
    /// Who the reply reaches ("claude on fedora") and the person's initial, as the thread's composer has them.
    pub to: String,
    pub initial: SharedString,
    menu: Option<Menu>,
    note: Option<String>,
    mono: &'static str,
    read: Option<Task<()>>,
    rows_read: Option<Task<()>>,
}

/// A severity as the frames write it: capitalised ("Major").
pub(crate) fn severity(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A stop's why as its title and what follows: "Check the plan before sending. A draft can outlive…"
/// splits after its first sentence.
pub(crate) fn title(why: &str) -> (&str, &str) {
    match why.split_once(". ") {
        Some((title, rest)) => (title, rest.trim()),
        None => (why.trim().trim_end_matches('.'), ""),
    }
}

/// A finding filed by an agent (a first pass), not by a person or pulled from GitHub.
pub(crate) fn by_agent(f: &Finding) -> bool {
    !matches!(f.sender.as_str(), "" | "you" | "github")
}

/// The row of a stop's line, on its side.
fn stop_row(rows: &[Row], line: u64, old: bool) -> usize {
    rows.iter()
        .position(|r| if old { r.old == Some(line) && r.kind != "add" } else { r.new == Some(line) && r.kind != "del" })
        .unwrap_or(0)
}

/// The rows shown for a stop: the change around its row as the TUI leaves it unfolded, at most 20 rows each way.
fn hunk(rows: &[Row], at: usize) -> Range<usize> {
    let folds = mallee::review::folds(rows, &HashSet::new(), false);
    let start = folds.iter().map(|f| f.1).filter(|&end| end <= at).max().unwrap_or(0);
    let end = folds.iter().map(|f| f.0).filter(|&start| start > at).min().unwrap_or(rows.len());
    start.max(at.saturating_sub(20))..end.min(at + 21)
}

impl ReviewView {
    pub(crate) fn new(root: PathBuf, step: usize, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            root,
            slug: None,
            state: None,
            kept: vec![],
            base: String::new(),
            step,
            seen: HashSet::new(),
            split: false,
            rows: HashMap::new(),
            line: None,
            quoting: true,
            reply: Input::default(),
            focus: cx.focus_handle(),
            to: String::new(),
            initial: SharedString::default(),
            menu: None,
            note: None,
            mono: crate::theme::mono(cx),
            read: None,
            rows_read: None,
        };
        view.read(cx);
        view
    }

    #[cfg(any(test, all(debug_assertions, feature = "proof")))]
    pub(crate) fn loaded(&self) -> bool {
        self.read.is_none() && self.rows_read.is_none()
    }

    fn state(&self) -> Option<&State> {
        self.state.as_ref()?.as_ref().ok()
    }

    pub(crate) fn stops(&self) -> usize {
        self.state().map_or(0, |s| s.path.len())
    }

    /// The review read again: after a write, or another review picked.
    fn read(&mut self, cx: &mut Context<Self>) {
        let (root, slug) = (self.root.clone(), self.slug.clone());
        let task = cx.background_spawn(async move {
            let reviews = Reviews::at(&root);
            let state = match &slug {
                Some(slug) => reviews.on(slug).state().map(Some),
                None => reviews.checkout_state(),
            };
            let state = state
                .map_err(|e| e.to_string())
                .and_then(|s| s.ok_or_else(|| "This checkout has no review yet.".to_owned()));
            (state, reviews.list().unwrap_or_default(), reviews.base().unwrap_or_default())
        });
        self.read = Some(cx.spawn(async move |this, cx| {
            let (state, kept, base) = task.await;
            this.update(cx, |view, cx| {
                view.read = None;
                view.rows.clear();
                (view.kept, view.base) = (kept, base);
                if let Ok(s) = &state {
                    view.step = view.step.min(s.path.len().saturating_sub(1));
                }
                view.state = Some(state);
                view.read_rows(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// The stop's file read, once.
    fn read_rows(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.state() else { return };
        let Some(stop) = state.path.get(self.step) else { return };
        if self.rows.contains_key(&stop.file) {
            return;
        }
        let (root, slug, file) = (self.root.clone(), state.slug.clone(), stop.file.clone());
        let task = cx.background_spawn(async move {
            let rows = Reviews::at(&root).on(&slug).file(&file).map_err(|e| e.to_string());
            (file, rows)
        });
        self.rows_read = Some(cx.spawn(async move |this, cx| {
            let (file, rows) = task.await;
            this.update(cx, |view, cx| {
                view.rows_read = None;
                view.rows.insert(file, rows);
                view.read_rows(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// The stop `step` of the path shown; the one left counts as seen.
    pub(crate) fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        if step >= self.stops() || step == self.step {
            return;
        }
        self.seen.insert(self.step);
        self.step = step;
        (self.line, self.quoting, self.menu) = (None, true, None);
        self.read_rows(cx);
        cx.notify();
    }

    fn resolve(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(state) = self.state() else { return };
        let (root, slug) = (self.root.clone(), state.slug.clone());
        let task = cx.background_spawn(async move { Reviews::at(&root).on(&slug).resolve(&id) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |view, cx| {
                view.note = result.err().map(|e| e.to_string());
                view.read(cx);
                cx.emit(Wrote);
            })
            .ok();
        })
        .detach();
    }

    /// The stop's rows, and the one its line is on.
    fn stop_rows(&self) -> Option<(&[Row], usize)> {
        let stop = self.state()?.path.get(self.step)?;
        let rows = self.rows.get(&stop.file)?.as_ref().ok()?;
        Some((rows, stop_row(rows, stop.line, stop.side == "old")))
    }

    /// The line a reply quotes: where it is, and its text.
    fn quote(&self) -> Option<(String, String)> {
        let stop = self.state()?.path.get(self.step)?;
        let (rows, at) = self.stop_rows()?;
        let row = rows.get(self.line.unwrap_or(at))?;
        let number = if row.kind == "del" { row.old } else { row.new };
        Some((format!("{}:{}", stop.file, number?), row.text.trim().to_owned()))
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let text = self.reply.buf.text.trim();
        if text.is_empty() {
            return;
        }
        let words = match self.quote().filter(|_| self.quoting) {
            Some((place, line)) => format!("{place} `{line}`\n\n{text}"),
            None => text.to_owned(),
        };
        cx.emit(Reply(words));
    }

    /// The thread took the reply.
    pub(crate) fn sent(&mut self, cx: &mut Context<Self>) {
        self.reply = Input::default();
        self.note = None;
        cx.notify();
    }

    /// The thread could not take it: it stays here.
    pub(crate) fn refused(&mut self, cx: &mut Context<Self>) {
        self.note = Some("The agent can't take a message now. Your reply is still here.".into());
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.reply.marked.is_some() {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if !e.keystroke.modifiers.modified() => {
                if !e.is_held {
                    self.send(cx);
                }
            }
            _ if self.reply.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What it is against: a range's base as written, else the repository's base branch.
    fn against(&self, state: &State) -> String {
        let revset = &state.target.revset;
        match revset.split_once("..") {
            Some((base, _)) if state.target.kind == "range" && !base.is_empty() => base.to_owned(),
            _ => self.base.clone(),
        }
    }

    fn button(&self, id: impl Into<gpui::ElementId>, t: &Theme) -> gpui::Stateful<Div> {
        let (hover, focus) = (t.hov, t.tint_s);
        div()
            .id(id)
            .role(Role::Button)
            .focusable()
            .tab_stop(true)
            .focus_visible(move |s| s.bg(focus))
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(24.))
            .rounded(px(5.))
    }

    fn menu(&self, items: Vec<(String, bool, gpui::Stateful<Div>)>, t: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let hover = t.hov;
        let menu = div()
            .id("review-menu")
            .role(Role::Menu)
            .min_w(px(170.))
            .p(px(5.))
            .rounded(px(8.))
            .bg(t.pop)
            .shadow_lg()
            .border_1()
            .border_color(t.line2)
            .text_color(t.t1)
            .occlude()
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    view.menu = None;
                    cx.notify();
                }),
            )
            .children(items.into_iter().map(move |(label, on, item)| {
                item.role(Role::MenuItem)
                    .aria_label(label.clone())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(div().w(px(12.)).child(if on { "✓" } else { "" }))
                    .child(label)
            }));
        div().absolute().right_0().top(px(26.)).child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(menu)))
    }

    fn path_bar(&self, state: &State, t: &Theme, cx: &Context<Self>) -> Div {
        let n = state.path.len();
        let stop = state.path.get(self.step);
        let part = state.path[..(self.step + 1).min(n)].iter().rev().map(|s| s.part.as_str()).find(|p| !p.is_empty());
        let crumb = part.or(stop.map(|s| title(&s.why).0)).unwrap_or_default().to_owned();
        let review = match state.target.number {
            Some(n) if state.target.kind == "pr" => format!("Review #{n}"),
            _ => "Review".to_owned(),
        };
        let arrow = |id: &'static str, back: bool, enabled: bool| {
            let chev = icon!("chev", if enabled { t.t2 } else { t.t3 }).size(px(13.));
            self.button(id, t)
                .debug_selector(move || id.into())
                .w(px(21.))
                .justify_center()
                .aria_label(if back { "Previous stop" } else { "Next stop" })
                .when(!enabled, |d| d.opacity(0.5))
                .child(if back { chev.with_transformation(Transformation::rotate(radians(std::f32::consts::PI))) } else { chev })
                .on_click(cx.listener(move |view, _, _, cx| {
                    let to = if back { view.step.checked_sub(1) } else { Some(view.step + 1) };
                    if let Some(to) = to {
                        view.go(to, cx);
                    }
                }))
        };
        let against = self.against(state);
        let base = self
            .button("review-base", t)
            .debug_selector(|| "review-base".into())
            .relative()
            .px(px(4.))
            .aria_label(format!("Against {against}"))
            .aria_expanded(self.menu == Some(Menu::Base))
            .child(format!("Against {against}"))
            .child(icon!("down", t.t3).size(px(11.)))
            .on_click(cx.listener(|view, _, _, cx| {
                view.menu = if view.menu == Some(Menu::Base) { None } else { Some(Menu::Base) };
                cx.notify();
            }))
            .when(self.menu == Some(Menu::Base), |d| {
                let items = self
                    .kept
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let slug = r.slug.clone();
                        let item = div().id(("review-kept", i)).on_click(cx.listener(move |view, _, _, cx| {
                            view.slug = Some(slug.clone());
                            (view.step, view.menu, view.line) = (0, None, None);
                            view.seen.clear();
                            view.read(cx);
                        }));
                        (r.label.clone(), r.slug == state.slug, item)
                    })
                    .collect();
                d.child(self.menu(items, t, cx))
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(53.))
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(t.t2)
            .child(div().flex_none().text_color(t.t1).child(review))
            .child(icon!("chev", t.t3).size(px(13.)))
            .child(div().min_w_0().truncate().child(crumb))
            .child(div().flex_1())
            .child(base)
            .when(n > 0, |d| {
                d.child(div().flex_none().ml(px(6.)).debug_selector(|| "review-count".into()).child(format!("{} of {n}", self.step + 1)))
                    .child(arrow("review-previous", true, self.step > 0))
                    .child(arrow("review-next", false, self.step + 1 < n))
            })
    }

    fn finding(&self, f: &Finding, t: &Theme, cx: &Context<Self>) -> Div {
        let id = f.id.clone();
        let body = f.posts.first().map_or(f.first.as_str(), |p| p.body.as_str());
        let (head, rest) = body.split_once('\n').unwrap_or((body, ""));
        let agent = by_agent(f);
        let who = if agent { format!("{} · First pass", f.sender) } else { f.sender.clone() };
        let selector = format!("resolve-{id}");
        let resolve = self
            .button(SharedString::from(selector.clone()), t)
            .debug_selector(move || selector)
            .px(px(4.))
            .aria_label(format!("Resolve {}", f.first))
            .child("Resolve");
        div()
            .ml(px(68.))
            .mr(px(14.))
            .my(px(11.))
            .pl(px(13.))
            .pb(px(1.))
            .border_l_2()
            .border_color(t.tint)
            .font_family(".SystemUIFont")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(t.t2)
                    .when(!f.severity.is_empty(), |d| {
                        d.child(div().text_color(t.wait).font_weight(FontWeight::MEDIUM).child(severity(&f.severity))).child("·")
                    })
                    .when(agent, |d| d.child(crate::icons::agent_icon(&f.sender, 14., t)))
                    .child(div().min_w_0().truncate().child(who))
                    .child(div().flex_1())
                    .child(resolve.on_click(cx.listener(move |view, _, _, cx| view.resolve(id.clone(), cx)))),
            )
            .child(
                div()
                    .mt(px(5.))
                    .mb(px(2.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.t1)
                    .child(head.trim().to_owned()),
            )
            .when(!rest.trim().is_empty(), |d| {
                d.child(div().text_size(px(14.)).line_height(px(21.)).text_color(t.t1).child(rest.trim().to_owned()))
            })
    }

    /// One side of a row: its number, sign and text, the quoted line lit.
    fn side(&self, row: Option<&Row>, i: usize, lang: &str, t: &Theme) -> Div {
        let Some(row) = row else { return div().flex_1().min_w_0().h(px(20.)) };
        let (sign, number) = match row.kind.as_str() {
            "add" => ("+", row.new),
            "del" => ("-", row.old),
            _ => (" ", row.new.or(row.old)),
        };
        let quoted = self.quoting && self.line.or(self.stop_rows().map(|r| r.1)) == Some(i);
        let text = div()
            .flex_none()
            .when(quoted, |d| d.bg(t.tint_s).border_b_1().border_color(t.tint))
            .child(thread::code(&row.text, lang, t));
        thread::code_row(number, Some(sign), text, t).flex_1().min_w_0().overflow_hidden().h(px(20.))
    }

    fn card(&self, state: &State, t: &Theme, cx: &Context<Self>) -> Div {
        let stop = &state.path[self.step];
        let file = state.files.iter().find(|f| f.path == stop.file);
        let (folder, name) = stop.file.rsplit_once('/').map_or(("", stop.file.as_str()), |(d, n)| (d, n));
        let layout = if self.split { "Split" } else { "Unified" };
        let header = div()
            .flex()
            .items_center()
            .h(px(32.))
            .px(px(14.))
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(t.t2)
            .border_b_1()
            .border_color(t.line)
            .child(icon!("file", t.t3).size(px(13.)))
            .when(!folder.is_empty(), |d| d.child(div().min_w_0().truncate().child(format!("{} /", folder.replace('/', " / ")))))
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(t.t1).child(name.to_owned()))
            .when_some(file, |d, f| {
                d.child(div().text_color(t.addt).child(format!("+{}", f.added)))
                    .child(div().text_color(t.delt).child(format!("−{}", f.removed)))
            })
            .child(div().flex_1())
            .child(
                self.button("review-layout", t)
            .debug_selector(|| "review-layout".into())
                    .px(px(4.))
                    .aria_label(format!("{layout}, show {}", if self.split { "unified" } else { "split" }))
                    .child(layout)
                    .child(icon!("down", t.t3).size(px(11.)))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.split = !view.split;
                        cx.notify();
                    })),
            )
            .child(
                self.button("review-more", t)
            .debug_selector(|| "review-more".into())
                    .relative()
                    .w(px(22.))
                    .justify_center()
                    .aria_label("More")
                    .child("⋯")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu = if view.menu == Some(Menu::More) { None } else { Some(Menu::More) };
                        cx.notify();
                    }))
                    .when(self.menu == Some(Menu::More), |d| {
                        let path = self.root.join(&stop.file);
                        let open = |id: &'static str, tab: Tab| {
                            div().id(id).debug_selector(move || id.into()).on_click(cx.listener(move |view, _, _, cx| {
                                view.menu = None;
                                cx.emit(tab.clone());
                            }))
                        };
                        let items = vec![
                            ("Open diff".to_owned(), false, open("review-open-diff", Tab::Diff(path.clone()))),
                            ("Open file".to_owned(), false, open("review-open-file", Tab::File(path))),
                        ];
                        d.child(self.menu(items, t, cx))
                    }),
            );
        let card = div().flex().flex_col().border_1().border_color(t.line2).rounded(px(6.)).overflow_hidden().child(header);
        let rows = match self.rows.get(&stop.file) {
            Some(Ok(rows)) => rows,
            Some(Err(error)) => return card.child(div().p(px(14.)).text_color(t.t3).child(error.clone())),
            None => return card.child(div().p(px(14.)).text_color(t.t3).child("Reading…")),
        };
        let at = stop_row(rows, stop.line, stop.side == "old");
        let lang = stop.file.rsplit('.').next().unwrap_or_default();
        let pairs = if self.split { mallee::review::pairs(rows) } else { vec![] };
        let mut code = div().py(px(7.)).font_family(self.mono).text_size(px(13.)).line_height(px(20.)).whitespace_nowrap();
        for i in hunk(rows, at) {
            let row = &rows[i];
            let facing = pairs.get(i).copied().flatten();
            let line = if self.split {
                // A removed line sits left of the added line it faces; that added line was drawn with it.
                if row.kind == "add" && facing.is_some() {
                    continue;
                }
                let (left, right) = match row.kind.as_str() {
                    "del" => (Some((row, i)), facing.map(|j| (&rows[j], j))),
                    "add" => (None, Some((row, i))),
                    _ => (Some((row, i)), Some((row, i))),
                };
                // Each half is half the card, whatever its line holds.
                let side = |s: Option<(&Row, usize)>| {
                    let (row, j) = s.map_or((None, i), |(r, j)| (Some(r), j));
                    div().w_1_2().flex_none().overflow_hidden().flex().child(self.side(row, j, lang, t))
                };
                div().flex().child(side(left)).child(div().w(px(1.)).bg(t.line)).child(side(right))
            } else {
                self.side(Some(row), i, lang, t)
            };
            code = code.child(
                div()
                    .id(("review-row", i))
                    .debug_selector(move || format!("review-row-{i}"))
                    .cursor_pointer()
                    .child(line)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        (view.line, view.quoting) = (Some(i), true);
                        window.focus(&view.focus, cx);
                        cx.notify();
                    })),
            );
            let ids = row.threads.iter().chain(facing.filter(|_| self.split).into_iter().flat_map(|j| &rows[j].threads));
            for id in ids {
                if let Some(f) = state.threads.iter().find(|f| f.id == *id && matches!(f.state.as_str(), "open" | "addressed")) {
                    code = code.child(self.finding(f, t, cx));
                }
            }
        }
        card.child(code)
    }

    fn reply_bar(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let quote = self.quote().filter(|_| self.quoting);
        let close = self
            .button("review-unquote", t)
            .debug_selector(|| "review-unquote".into())
            .w(px(18.))
            .h(px(18.))
            .justify_center()
            .aria_label("Don't quote the line")
            .child(icon!("x", t.t2).size(px(10.)))
            .on_click(cx.listener(|view, _, _, cx| {
                view.quoting = false;
                cx.notify();
            }));
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mb(px(7.))
            .pl(px(11.))
            .py(px(1.))
            .border_l_2()
            .border_color(t.tint)
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(t.t2)
            .when_some(quote, |d, (place, line)| {
                d.child(div().flex_none().child(place)).child(div().min_w_0().truncate().font_family(self.mono).text_color(t.t1).child(line))
            })
            .child(div().flex_1())
            .child(div().flex_none().debug_selector(|| "review-to".into()).child(format!("To {}", self.to)))
            .when(self.quoting, |d| d.child(close));
        let avatar = div()
            .absolute()
            .left(px(-40.))
            .top(px(1.))
            .size(px(22.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgb(0x5e6ad2))
            .text_color(gpui::rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(10.))
            .child(self.initial.clone());
        let field = div()
            .text_size(px(16.))
            .line_height(px(23.))
            .on_key_down(cx.listener(Self::key_down))
            .child(self.field("Reply about this line…".into(), 23., t, cx));
        div()
            .relative()
            .mt(px(22.))
            .ml(px(40.))
            .mb(px(36.))
            .child(avatar)
            .child(head)
            .child(self.bind_field(field, cx).id("review-reply").debug_selector(|| "review-reply".into()).role(Role::TextInput).aria_label(format!("Reply to {}", self.to)))
            .when_some(self.note.clone(), |d, note| d.child(div().mt(px(6.)).text_size(px(12.5)).text_color(t.t3).child(note)))
    }
}

impl Field for ReviewView {
    fn input(&self) -> &Input {
        &self.reply
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.reply
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}

impl Render for ReviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let page = div()
            .id("review-page")
            .debug_selector(|| "review-page".into())
            .size_full()
            .overflow_y_scroll()
            .px(px(36.))
            .font_family(".SystemUIFont")
            .text_color(t.t1);
        let message = |text: String| page_message(text, t);
        let state = match &self.state {
            Some(Ok(state)) => state,
            Some(Err(error)) => return page.child(message(error.clone())),
            None => return page.child(message("Reading the review…".into())),
        };
        let page = page.child(self.path_bar(state, t, cx));
        let Some(stop) = state.path.get(self.step) else {
            return page.child(message("This review has no reading path yet: `mallee review path set` writes one.".into()));
        };
        let (heading, why) = title(&stop.why);
        page.child(
            div()
                .mt(px(5.))
                .mb(px(6.))
                .text_size(px(21.))
                .line_height(px(26.))
                .font_weight(FontWeight::SEMIBOLD)
                .debug_selector(|| "review-title".into())
                .child(heading.to_owned()),
        )
        .child(div().mb(px(19.)).text_size(px(14.)).line_height(px(20.)).text_color(t.t2).child(if why.is_empty() {
            format!("{}:{}", stop.file, stop.line)
        } else {
            why.to_owned()
        }))
        .child(self.card(state, t, cx))
        .child(self.reply_bar(t, cx))
    }
}

impl crate::Shell {
    /// The selected thread's Review view, made for its checkout on first use; `step` goes to that stop.
    pub(crate) fn review_view(&mut self, step: Option<usize>, cx: &mut Context<Self>) -> Option<gpui::Entity<ReviewView>> {
        let root = self.tree.as_ref()?.path.clone();
        let (to, initial) = self
            .document
            .as_ref()
            .map(|doc| {
                let doc = doc.read(cx);
                (doc.compose.recipient(), doc.initial.clone())
            })
            .unwrap_or_default();
        let tabs = self.tabs.get_mut(self.selected.as_ref()?)?;
        let view = match &tabs.review {
            Some((read, view)) if *read == root => view.clone(),
            _ => {
                let view = cx.new(|cx| ReviewView::new(root.clone().into(), step.unwrap_or(0), cx));
                cx.subscribe(&view, |shell, view, Reply(words): &Reply, cx| {
                    let took = shell.document.as_ref().is_some_and(|doc| doc.update(cx, |d, cx| d.say(words.clone(), cx)));
                    view.update(cx, |v, cx| if took { v.sent(cx) } else { v.refused(cx) });
                })
                .detach();
                cx.subscribe(&view, |shell, _, _: &Wrote, cx| shell.reread_panel(cx)).detach();
                cx.subscribe(&view, |shell, _, tab: &Tab, cx| shell.open_tab(tab.clone(), cx)).detach();
                cx.observe(&view, |shell, _, cx| shell.sync_walk(cx)).detach();
                tabs.review = Some((root, view.clone()));
                view
            }
        };
        view.update(cx, |v, cx| {
            if let Some(step) = step {
                v.go(step, cx);
            }
            if v.to != to || v.initial != initial {
                (v.to, v.initial) = (to, initial);
                cx.notify();
            }
        });
        Some(view)
    }

    /// The Review tab shown, at stop `step` when one is given.
    pub(crate) fn open_review(&mut self, step: Option<usize>, cx: &mut Context<Self>) {
        self.open_tab(Tab::Review, cx);
        self.review_view(step, cx);
        self.sync_walk(cx);
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl crate::Shell {
    /// `MALLEE_DESKTOP_OPEN=review`: opens the Review tab, walks to the third stop, quotes its line and drafts a
    /// reply, then saves `MALLEE_DESKTOP_SHOT`. With `MALLEE_DESKTOP_FRAMES=<dir>` it saves a frame every 100 ms
    /// while it steps, splits, goes back from the panel's path, and types and sends the reply.
    pub(crate) fn proof_review(&mut self, cx: &mut Context<Self>) -> bool {
        if std::env::var("MALLEE_DESKTOP_OPEN").as_deref() != Ok("review") {
            return false;
        }
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(PathBuf::from);
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            wait(1500).await;
            let Ok(Some(view)) = this.update(cx, |s, cx| {
                s.open_review(None, cx);
                s.review_view(None, cx)
            }) else {
                eprintln!("No checkout to review");
                return cx.update(|cx| cx.quit());
            };
            while !cx.update(|cx| view.read(cx).loaded()) {
                wait(50).await;
            }
            wait(500).await;
            let window = cx.update(|cx| cx.windows()[0]);
            let mut n = 0;
            let mut frame = |cx: &mut gpui::AsyncApp, count: usize| {
                let Some(dir) = &frames else { return };
                for _ in 0..count {
                    window
                        .update(cx, |_, w, cx| {
                            w.draw(cx).clear(cx);
                            w.render_to_image().expect("render").save(dir.join(format!("frame-{n:04}.png"))).expect("save");
                        })
                        .ok();
                    n += 1;
                }
            };
            let act = |cx: &mut gpui::AsyncApp, f: &dyn Fn(&mut ReviewView, &mut Window, &mut Context<ReviewView>)| {
                window.update(cx, |_, w, cx| view.update(cx, |v, cx| f(v, w, cx))).ok();
            };
            for _ in 0..6 {
                frame(cx, 1);
                wait(100).await;
            }
            for step in [1, 2] {
                act(cx, &|v, _, cx| v.go(step, cx));
                wait(300).await;
                for _ in 0..6 {
                frame(cx, 1);
                wait(100).await;
            }
            }
            if frames.is_some() {
                act(cx, &|v, _, cx| {
                    v.split = true;
                    cx.notify();
                });
                for _ in 0..8 {
                frame(cx, 1);
                wait(100).await;
            }
                act(cx, &|v, _, cx| {
                    v.split = false;
                    cx.notify();
                });
                // Back to the first stop from the panel's path, and on to the third again.
                this.update(cx, |s, cx| s.open_review(Some(0), cx)).ok();
                for _ in 0..6 {
                frame(cx, 1);
                wait(100).await;
            }
                this.update(cx, |s, cx| s.open_review(Some(2), cx)).ok();
                for _ in 0..4 {
                frame(cx, 1);
                wait(100).await;
            }
            }
            act(cx, &|v, w, cx| {
                v.line = v.stop_rows().map(|r| r.1);
                w.focus(&v.focus, cx);
                cx.notify();
            });
            for _ in 0..3 {
                frame(cx, 1);
                wait(100).await;
            }
            let text = "Compare the plan ID too. Add a test that switches between two plans at revision 4.";
            for c in text.chars() {
                // ponytail: a few bytes leaked per key, once, in a proof run.
                let key: &'static str = if c == ' ' { "space" } else { c.to_string().leak() };
                if let Ok(stroke) = gpui::Keystroke::parse(key) {
                    window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                }
                for _ in 0..1 {
                frame(cx, 1);
                wait(100).await;
            }
            }
            if frames.is_some() {
                for _ in 0..5 {
                frame(cx, 1);
                wait(100).await;
            }
                window.update(cx, |_, w, cx| w.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx)).ok();
                for _ in 0..15 {
                    wait(100).await;
                    for _ in 0..1 {
                frame(cx, 1);
                wait(100).await;
            }
                }
            }
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.render_to_image().expect("render").save(&shot).expect("save");
                })
                .ok();
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

fn page_message(text: String, t: &Theme) -> Div {
    div().pt(px(36.)).text_center().text_color(t.t3).child(text)
}

#[cfg(test)]
pub(crate) mod tests;
