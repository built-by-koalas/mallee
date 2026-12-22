//! How a design is drawn: the title bar's words, the canvas with its frames, pins and thread, and the toolbar.
use super::{DesignsView, Menu, OpenThread, Press, Shot, Tool, Writing};
use crate::{Theme, compose::input::Field, icons::agent_icon, review::menu, theme::mono};
use gpui::{
    Bounds, BoxShadow, Context, CursorStyle, Div, ElementId, FontWeight, Hsla, MouseButton, PathBuilder, Pixels, Role, ScrollDelta,
    Stateful, Window, canvas, div, fill, img, point, prelude::*, px, rgb, size,
};
use mallee::design::{self, Comment, Frame, Kind};

/// A thread beside its pin: how far from it, and how wide. BESIDE is the room the two take.
const CARD: f32 = 249.;
const GAP: f32 = 60.;
pub(super) const BESIDE: f32 = 300.;

fn button(id: impl Into<ElementId>, name: &str, t: &Theme) -> Stateful<Div> {
    let hover = t.hov;
    pressable(id, name, t).hover(move |s| s.bg(hover))
}

fn pressable(id: impl Into<ElementId>, name: &str, t: &Theme) -> Stateful<Div> {
    let (focus, label) = (t.tint_s, name.to_owned());
    div()
        .id(id)
        .debug_selector(|| format!("designs-{name}"))
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .focus_visible(move |s| s.bg(focus))
        .cursor_pointer()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .rounded(px(6.))
}

/// "claude", "8 min ago".
fn said(by: &str, at: i64, t: &Theme) -> Div {
    let agent = by.split('@').next().filter(|a| mallee::mux::AGENTS.contains(a));
    let ago = mallee::notes::ago(at);
    let ago = ago.strip_suffix("m ago").map_or(ago.clone(), |m| format!("{m} min ago"));
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .mb(px(6.))
        .text_size(px(13.))
        .children(agent.map(|a| agent_icon(a, 14., t)))
        .child(div().font_weight(FontWeight::MEDIUM).child(if by == "you" { "You".to_owned() } else { by.to_owned() }))
        .child(div().text_size(px(12.)).text_color(t.t2).child(ago))
}

/// What an element is called beside its frame's name.
fn called(name: &str) -> &str {
    match name {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "Heading",
        "p" => "Paragraph",
        "a" => "Link",
        "button" => "Button",
        "img" | "svg" | "picture" => "Image",
        "ul" | "ol" => "List",
        "li" => "List item",
        "input" | "textarea" | "select" => "Field",
        "table" => "Table",
        "section" | "div" | "main" | "header" | "footer" | "nav" | "aside" | "article" => "Group",
        "span" | "b" | "strong" | "i" | "em" | "small" | "label" => "Text",
        other => other,
    }
}

fn colour([r, g, b, a]: [u8; 4]) -> Hsla {
    gpui::Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }.into()
}

/// Something said over the canvas.
fn said_over(name: &'static str, t: &Theme) -> Div {
    let said = div().debug_selector(|| name.into()).block_mouse_except_scroll().flex().items_center().gap(px(12.)).max_w(px(560.));
    said.px(px(12.)).py(px(6.)).rounded(px(8.)).bg(t.pop).border_1().border_color(t.line2).shadow_lg()
}

/// A box laid out at a place of the canvas.
fn at([x, y, w, h]: [f32; 4]) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

fn menu_item(
    label: String,
    on: bool,
    pick: impl Fn(&mut DesignsView, &mut Context<DesignsView>) + 'static,
    cx: &Context<DesignsView>,
) -> (String, bool, Stateful<Div>) {
    let selector = format!("designs-menu-{label}");
    let row = div().id(gpui::SharedString::from(label.clone())).debug_selector(|| selector).on_click(cx.listener(move |v, _, _, cx| {
        cx.stop_propagation();
        v.menu = None;
        pick(v, cx);
        cx.notify();
    }));
    (label, on, row)
}

impl DesignsView {
    /// A word that opens a menu below it, or above it from the toolbar.
    fn opens(&self, which: Menu, id: &'static str, label: Div, above: bool, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let open = self.menu == Some(which);
        button(id, id, t)
            .relative()
            .aria_expanded(open)
            .child(label)
            .when(which != Menu::More, |d| d.child(icon!("down", t.t2).size(px(13.))))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.menu = if open { None } else { Some(which) };
                cx.notify();
            }))
            .when(open, |d| {
                let list = menu("designs-menu", self.items(which, cx), |v: &mut Self| v.menu = None, t, cx);
                let place = div().absolute().when(above, |p| p.bottom(px(26.))).when(!above, |p| p.top(px(24.)));
                d.child(
                    place
                        .when(which == Menu::More || above, |p| p.right_0())
                        .when(which != Menu::More && !above, |p| p.left_0())
                        .child(list),
                )
            })
    }

    fn items(&self, which: Menu, cx: &Context<Self>) -> Vec<(String, bool, Stateful<Div>)> {
        match which {
            Menu::Design => {
                let mut all: Vec<&String> = self.shelf().map_or(vec![], |s| s.listed.iter().collect());
                // Canvases, then systems, then databases; the last written first in each.
                all.sort_by_key(|s| design::kind(s).0 as u8);
                all.into_iter()
                    .map(|slug| {
                        let label = match design::kind(slug) {
                            (Kind::Canvas, name) => name.to_owned(),
                            (kind, name) => format!("{} › {name}", place_of(kind)),
                        };
                        let go = slug.clone();
                        menu_item(label, self.slug.as_ref() == Some(slug), move |v, cx| v.show(v.place.clone(), Some(go.clone()), cx), cx)
                    })
                    .collect()
            }
            Menu::Project => {
                let item = |p: &super::Place| {
                    let go = p.clone();
                    menu_item(
                        p.0.clone(),
                        *p == self.place,
                        move |v, cx| {
                            if v.place != go {
                                v.show(go.clone(), None, cx)
                            }
                        },
                        cx,
                    )
                };
                self.places.iter().map(item).collect()
            }
            Menu::More => {
                let file = self.shelf().zip(self.design()).map(|(s, d)| s.dir.join(format!("{}.mled", d.slug)));
                let copy = move |v: &mut Self, cx: &mut Context<Self>| {
                    if let Some(file) = &file {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(file.to_string_lossy().into_owned()));
                        v.notice = Some("Copied the file's path".into());
                    }
                };
                vec![
                    menu_item("Copy file path".into(), false, copy, cx),
                    menu_item("Draw again".into(), false, |v, cx| v.draw_again(cx), cx),
                ]
            }
            Menu::Zoom => [0.25, 0.5, 1., 2.]
                .into_iter()
                .map(|z: f32| {
                    menu_item(format!("{}%", z * 100.), (self.zoom - z).abs() < 0.001, move |v, cx| v.zoom_to(z, v.middle(), cx), cx)
                })
                .collect(),
        }
    }

    /// The title bar's left: where this is, the design's name and the project's.
    pub(crate) fn crumbs(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let (kind, name) = self.design().map_or((Kind::Canvas, ""), |d| design::kind(&d.slug));
        let project = format!("{} · {}", self.place.0, mallee::places::this_host());
        div()
            .flex()
            .items_center()
            .min_w_0()
            .text_size(px(13.5))
            .child(div().text_color(t.t3).child(place_of(kind)))
            .when(!name.is_empty(), |d| {
                d.child(div().mx(px(6.)).text_color(t.t3).child("›")).child(self.opens(
                    Menu::Design,
                    "design",
                    div().font_weight(FontWeight::MEDIUM).child(name.to_owned()),
                    false,
                    t,
                    cx,
                ))
            })
            .child(
                self.opens(Menu::Project, "project", div().child(project), false, t, cx).ml(px(11.)).text_size(px(12.5)).text_color(t.t3),
            )
    }

    /// The title bar's right.
    pub(crate) fn actions(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let source = self.shelf().and_then(|s| s.source.as_ref()).map(|(what, _)| *what);
        let more = div().px(px(5.)).child(icon!("more", t.t2));
        div().flex().flex_none().items_center().gap(px(6.)).text_size(px(13.)).text_color(t.t2).when(self.design().is_some(), |d| {
            d.child(
                button("copy", "copy", t)
                    .px(px(8.))
                    .h(px(24.))
                    // Nothing to copy until an element is picked.
                    .when(source.is_none() && self.picked.is_none(), |b| b.text_color(t.t3))
                    .child(format!("Copy as {}", source.unwrap_or("HTML")))
                    .on_click(cx.listener(|v, _, _, cx| v.copy(cx))),
            )
            .child(self.opens(Menu::More, "more", more, false, t, cx))
        })
    }

    fn label(&self, f: &Frame, t: &Theme, cx: &Context<Self>) -> Div {
        let [x, y, w, _] = self.placed(f, [0., 0., f.width as f32, f.height as f32]);
        let mine = matches!(&self.writing, Some(Writing::Text(s, _)) if s.frame == f.name);
        let editor = self.editors.iter().find(|e| e.frames.contains(&f.name));
        let by = div().flex().flex_none().items_center().gap(px(5.)).ml_auto().text_size(px(12.5)).text_color(t.t2);
        let name = f.name.clone();
        let pick = button(gpui::SharedString::from(format!("name-{name}")), &format!("name-{name}"), t)
            .min_w_0()
            // The canvas under it takes no click of its own.
            .block_mouse_except_scroll()
            .child(div().truncate().child(name.clone()))
            .on_click(cx.listener(move |v, _, _, cx| {
                if let Some(whole) = v.whole(&name).filter(|_| v.settled()) {
                    (v.picked, v.open) = (Some(whole), None);
                }
                cx.notify();
            }));
        at([x, y - 31., w.max(60.), 21.])
            .flex()
            .items_center()
            .gap(px(9.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(13.))
            .bg(t.bg)
            .child(pick)
            .when(mine || editor.is_none(), |d| d.child(div().text_color(t.t2).child(format!("{} × {}", f.width, f.height))))
            .when(mine, |d| d.child(by.child(icon!("pencil", t.t2).size(px(13.))).child("You’re editing")))
            .when_some(editor.filter(|_| !mine), |d, e| {
                let id = e.thread.clone();
                let title = self.titles.get(&e.thread).cloned().unwrap_or_else(|| e.agent.clone());
                let open = button(gpui::SharedString::from(format!("editor-{}", f.name)), &format!("editor-{}", f.name), t)
                    .block_mouse_except_scroll()
                    .child("Last edit ·")
                    .child(agent_icon(&e.agent, 14., t))
                    .child(div().max_w(px(180.)).truncate().child(title))
                    .child(icon!("chev", t.t2).size(px(13.)))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenThread(id.clone()))));
                d.child(div().flex().flex_none().ml_auto().text_size(px(12.5)).text_color(t.t2).child(open))
            })
    }

    /// A frame's picture, or why there is none yet.
    fn picture(&self, f: &Frame, t: &Theme) -> Div {
        let shot: Option<&Shot> = self.shots.get(&f.name);
        let whole = at(self.placed(f, [0., 0., f.width as f32, f.height as f32])).debug_selector(|| format!("designs-frame-{}", f.name));
        let paper = self.kind() == Kind::Canvas;
        let whole = whole.when(paper, |d| {
            let soft = BoxShadow {
                color: gpui::black().opacity(0.13),
                offset: point(px(0.), px(5.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            };
            let edge =
                BoxShadow { color: t.line2, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false };
            d.shadow(vec![soft, edge])
        });
        // Without Chrome it is said once, above them all.
        let draws = self.shelf().is_some_and(|s| s.draws);
        let failed = shot.and_then(|s| s.failed.as_ref()).filter(|_| draws).map(|(_, why)| why.clone());
        match shot.and_then(|s| s.image.clone()) {
            // On white, as in a browser. A diagram is drawn straight on the canvas.
            Some(image) => whole.when(paper, |d| d.bg(rgb(0xffffff))).child(img(image).size_full()),
            None => whole
                .flex()
                .items_center()
                .justify_center()
                .p(px(16.))
                .overflow_hidden()
                .text_color(t.t3)
                .when(paper, |d| d.bg(t.side))
                .when(draws, |d| d.child(failed.clone().unwrap_or_else(|| "Drawing…".into()))),
        }
        // An old picture stays when the new one could not be drawn, and says so.
        .when(failed.is_some() && shot.is_some_and(|s| s.image.is_some()), |d| {
            d.child(div().absolute().bottom_0().left_0().right_0().p(px(8.)).bg(t.pop).text_color(t.fail).child(failed.unwrap_or_default()))
        })
    }

    /// Whether a frame is not seen for want of Chrome.
    fn missing(&self) -> bool {
        self.shelf().is_some_and(|s| !s.draws) && self.shots.values().any(|s| s.failed.is_some())
    }

    /// Where each thread's pin is, its middle on the canvas: past the frame's right edge at its element's height
    /// (on a diagram, at the element's corner), one below another on the same spot; its element gone, down that edge.
    pub(super) fn pins(&self) -> Vec<(Vec<&Comment>, [f32; 2])> {
        let mut out: Vec<(Vec<&Comment>, [f32; 2])> = vec![];
        for thread in self.threads() {
            let Some(f) = self.frame(&thread[0].frame) else { continue };
            let [x, y, w, _] = self.placed(f, [0., 0., f.width as f32, f.height as f32]);
            let shot = self.shots.get(&f.name);
            let element = shot
                .filter(|_| !thread[0].detached)
                .and_then(|s| s.elements.iter().find(|e| e.mark.as_deref() == Some(thread[0].mark.as_str())))
                .or_else(|| self.sent.as_ref().filter(|(id, _)| *id == thread[0].id).and_then(|(_, spot)| self.element(spot)));
            let mut pin = match element.map(|e| self.placed(f, e.at)) {
                Some([ex, ey, ew, _]) if self.kind() != Kind::Canvas => [ex + ew, ey],
                Some([_, ey, ..]) => [x + w + 14., ey + 12.],
                None => [x + w + 14., y + 20.],
            };
            while out.iter().any(|(_, p)| (p[0] - pin[0]).abs() < 24. && (p[1] - pin[1]).abs() < 24.) {
                pin[1] += 28.;
            }
            out.push((thread, pin));
        }
        out
    }

    fn pin(&self, thread: &[&Comment], [x, y]: [f32; 2], t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let id = thread[0].id;
        let gone = thread[0].detached;
        pressable(("pin", id as u64), &format!("pin-{id}"), t)
            .block_mouse_except_scroll()
            .absolute()
            .left(px(x - 10.))
            .top(px(y - 10.))
            .size(px(20.))
            .justify_center()
            .rounded_full()
            .bg(if gone { t.sel } else { t.tint })
            .hover(|s| s.opacity(0.9))
            .text_color(if gone { t.t2 } else { t.on_pri })
            .text_size(px(12.))
            .line_height(px(20.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(thread.len().to_string())
            .on_click(cx.listener(move |v, _, _, cx| {
                // A thread can be read beside a text being edited.
                if matches!(v.writing, Some(Writing::Text(..))) || v.settled() {
                    v.open = if v.open == Some(id) { None } else { Some(id) };
                }
                cx.notify();
            }))
    }

    /// The field with what sends it.
    fn field_box(&self, placeholder: &str, send: &'static str, t: &Theme, cx: &Context<Self>) -> Div {
        div()
            .child(
                self.bind_field(self.field(placeholder.into(), 20., t, cx).text_size(px(14.)).line_height(px(20.)), cx)
                    .debug_selector(|| "designs-field".into())
                    .relative()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .bg(t.sel),
            )
            .child(
                self.acts(t)
                    .child(button("send", "send", t).text_color(t.tint_t).child(send).on_click(cx.listener(|v, _, _, cx| v.send(cx))))
                    .child(button("cancel", "cancel", t).child("Cancel").on_click(cx.listener(|v, _, _, cx| {
                        if !v.busy {
                            v.stop_writing();
                        }
                        cx.notify();
                    }))),
            )
    }

    fn acts(&self, t: &Theme) -> Div {
        div().flex().gap(px(20.)).mt(px(8.)).text_size(px(13.)).text_color(t.t2)
    }

    /// The open thread, or the comment being written, beside its pin, with a line to it.
    fn card(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let area = self.area.get().size;
        let (wide, high) = (f32::from(area.width), f32::from(area.height));
        let (pin, body) = match (&self.writing, self.open) {
            (Some(Writing::Comment(spot)), _) => {
                let (f, e) = (self.frame(&spot.frame)?, self.element(spot));
                let [x, y, w, _] = self.placed(f, e.map_or([0., 0., f.width as f32, 0.], |e| e.at));
                (([x + w, y]), self.field_box("Comment…", "Comment", t, cx))
            }
            (writing, Some(id)) => {
                let (thread, pin) = self.pins().into_iter().find(|(thread, _)| thread.iter().any(|c| c.id == id))?;
                let id = thread[0].id;
                let body = div()
                    .children(thread.iter().map(|c| div().mb(px(10.)).child(said(&c.by, c.at, t)).child(c.text.clone())))
                    .when(thread[0].detached, |d| {
                        d.child(div().text_size(px(12.)).text_color(t.t3).child("Its element is gone from the design."))
                    });
                let body = if matches!(writing, Some(Writing::Reply(_))) {
                    body.child(self.field_box("Reply…", "Reply", t, cx))
                } else {
                    let act = |name: &'static str| button(name, name, t);
                    body.child(
                        self.acts(t)
                            .mt(px(-2.))
                            .child(act("reply").child("Reply…").on_click(cx.listener(move |v, _, _, cx| {
                                v.write(Writing::Reply(id), "");
                                cx.notify();
                            })))
                            .child(act("resolve").child("Resolve").on_click(cx.listener(move |v, _, _, cx| v.resolve(id, cx)))),
                    )
                };
                (pin, body)
            }
            _ => return None,
        };
        let [x, y] = pin;
        let diagram = self.kind() != Kind::Canvas;
        // Beside a diagram's element there is more of the diagram: the thread goes above it when there is room.
        let above = diagram && y > 170.;
        let card = if diagram { 293. } else { CARD };
        let left = (x + if above { 100. } else { GAP - 14. }).min(wide - card - 16.).max(8.);
        let top = if above { y - 165. } else { (y - 10.).min(high - 120.).max(8.) };
        let color = t.t3;
        let line = canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                let on = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                let mut path = PathBuilder::stroke(px(1.35)).dash_array(&[px(3.), px(4.)]);
                if above {
                    path.move_to(on(x, y - 10.));
                    path.line_to(on(x, top + 22.));
                    path.curve_to(on(x + 12., top + 10.), on(x, top + 10.));
                    path.line_to(on(left, top + 10.));
                } else {
                    path.move_to(on(x + 10., y));
                    path.line_to(on(left, y));
                }
                if left > x + 12.
                    && let Ok(path) = path.build()
                {
                    window.paint_path(path, color);
                }
            },
        )
        .absolute()
        .size_full();
        Some(
            div().absolute().size_full().child(line).child(
                div()
                    .debug_selector(|| "designs-thread".into())
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(card))
                    .pl(px(15.))
                    .pb(px(1.))
                    .border_l_2()
                    .border_color(t.tint)
                    .bg(t.bg)
                    .shadow(vec![BoxShadow {
                        color: t.bg,
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(10.),
                        spread_radius: px(4.),
                        inset: false,
                    }])
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .occlude()
                    .child(body),
            ),
        )
    }

    /// The field over the text it edits, in that text's own look.
    fn text_editor(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let Some(Writing::Text(spot, _)) = &self.writing else { return None };
        // Saved: the element drawn may be of the new version while the words are still up.
        let shot = self.shots.get(&spot.frame)?;
        let (f, text) = (self.frame(&spot.frame)?, shot.elements.iter().find(|e| e.path == spot.path)?.text.as_ref()?);
        let [x, y, w, h] = self.placed(f, text.at);
        let z = self.zoom;
        let one_line = text.at[3] < text.line * 1.5;
        let line = text.line * z;
        let fonts = cx.text_system();
        let family = text.family.split(',').map(|n| n.trim().trim_matches(['"', '\''])).find(|n| {
            let font = fonts.resolve_font(&gpui::font(n.to_string()));
            fonts.get_font_for_id(font).is_some_and(|f| f.family.eq_ignore_ascii_case(n))
        });
        let family = family.map(str::to_owned).or_else(|| text.family.contains("mono").then(|| mono(cx).to_owned()));
        let behind = if text.behind[3] > 0 {
            colour(text.behind)
        } else if self.kind() == Kind::Canvas {
            rgb(0xffffff).into()
        } else {
            t.bg
        };
        let field = self
            .field(String::new(), line, t, cx)
            .text_size(px(text.size * z))
            .line_height(px(line))
            .font_weight(FontWeight(text.weight))
            .text_color(colour(text.color))
            .when_some(family, |d, family| d.font_family(family))
            .when(one_line, |d| d.whitespace_nowrap());
        Some(
            div()
                .debug_selector(|| "designs-text".into())
                .absolute()
                .left(px(x - 2.))
                .top(px(y - 1.))
                .min_w(px(w + 4.))
                .when(!one_line, |d| d.w(px(w + 6.)))
                .min_h(px(h + 2.))
                .bg(behind)
                .border_1()
                .border_color(t.pri)
                .occlude()
                .child(self.bind_field(div().relative().px(px(1.)).bg(t.tint.opacity(0.14)).child(field), cx)),
        )
    }

    /// The box drawn with the frame tool, and then the name it is asked for.
    fn new_frame(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let (f, asked) = match (&self.writing, &self.press) {
            (Some(Writing::Frame(f)), _) => (f.clone(), true),
            (_, Some(p)) if p.frame && p.moved => (self.drawn_box(p), false),
            _ => return None,
        };
        let [x, y, w, h] = self.placed(&f, [0., 0., f.width as f32, f.height as f32]);
        let area = self.area.get().size;
        let left = (x + w + 12.).min(f32::from(area.width) - 236.).max(8.);
        let ask = div()
            .absolute()
            .left(px(left))
            .top(px(y.min(f32::from(area.height) - 120.).max(8.)))
            .w(px(220.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(t.pop)
            .border_1()
            .border_color(t.line2)
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .flex()
                    .gap(px(7.))
                    .mb(px(8.))
                    .child("New frame")
                    .child(div().text_color(t.t3).child(format!("{} × {}", f.width, f.height))),
            )
            .when(asked, |d| d.child(self.field_box("Its name", "Add", t, cx)));
        Some(
            div().absolute().size_full().child(at([x, y, w, h]).border_1().border_color(t.tint).bg(t.tint_s)).when(asked, |d| d.child(ask)),
        )
    }

    /// The box between where a press began and where it is, in the design's own pixels.
    pub(super) fn drawn_box(&self, p: &Press) -> Frame {
        let on = |p| {
            let p = self.on_canvas(p);
            ((p.x - self.at.x) / self.zoom, (p.y - self.at.y) / self.zoom)
        };
        let ((ax, ay), (bx, by)) = (on(p.from), on(p.now));
        Frame {
            name: String::new(),
            x: ax.min(bx).round() as i64,
            y: ay.min(by).round() as i64,
            width: (ax - bx).abs().round() as u32,
            height: (ay - by).abs().round() as u32,
        }
    }

    /// "notes › Heading": what is picked. On a diagram, what the element says.
    pub(super) fn picked_words(&self) -> Option<String> {
        let spot = self.picked.as_ref()?;
        if spot.path.is_empty() && self.kind() == Kind::Canvas {
            return Some(format!("{}  ›  Frame", spot.frame));
        }
        let e = self.element(spot)?;
        if self.kind() == Kind::Canvas {
            let what = match (called(&e.name), &e.text) {
                // Many designs set their headings in plain divs.
                ("Group" | "Text", Some(t)) => {
                    if t.size >= 24. {
                        "Heading"
                    } else {
                        "Text"
                    }
                }
                (what, _) => what,
            };
            return Some(format!("{}  ›  {what}", spot.frame));
        }
        let inside = self.shots.get(&spot.frame)?.elements.iter().filter(|e| e.path.starts_with(&spot.path));
        inside.filter_map(|e| e.text.as_ref()).map(|t| t.words.clone()).next()
    }

    fn toolbar(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let bar = div().flex().flex_none().items_center().h(px(36.)).border_t_1().border_color(t.line).gap(px(4.)).pl(px(14.)).pr(px(10.));
        let bar = bar.text_size(px(13.)).text_color(t.t2);
        if self.design().is_none() {
            return bar;
        }
        let sep = || div().flex_none().w(px(1.)).h(px(14.)).mx(px(4.)).bg(t.line2);
        let tool = |tool: Tool, name: &'static str, icon: fn(Hsla) -> gpui::Svg| {
            let on = self.tool == tool;
            button(name, name, t)
                .aria_selected(on)
                .px(px(7.))
                .h(px(22.))
                .when(on, |b| b.bg(t.sel))
                .child(icon(if on { t.tint_t } else { t.t2 }).size(px(16.)))
                .on_click(cx.listener(move |v, _, _, cx| v.use_tool(tool, cx)))
        };
        let step = |name: &'static str, by: f32| {
            button(name, name, t).px(px(7.)).h(px(22.)).on_click(cx.listener(move |v, _, _, cx| v.zoom_to(v.zoom * by, v.middle(), cx)))
        };
        bar.child(tool(Tool::Select, "Select", |c| icon!("select", c)))
            .child(tool(Tool::Pan, "Pan", |c| icon!("hand", c)))
            .when(self.kind() == Kind::Canvas, |b| b.child(tool(Tool::Frame, "Frame", |c| icon!("frame", c))))
            .child(tool(Tool::Text, "Text", |c| icon!("text", c)))
            .child(tool(Tool::Comment, "Comment", |c| icon!("bubble", c)))
            .child(sep())
            .child(div().flex_1().min_w_0().px(px(7.)).truncate().children(self.picked_words()))
            .child(step("Zoom out", 0.8).text_size(px(16.)).child("−"))
            .child(self.opens(Menu::Zoom, "zoom", div().child(format!("{}%", (self.zoom * 100.).round())), true, t, cx).px(px(7.)))
            .child(step("Zoom in", 1.25).child(icon!("plus", t.t2).size(px(13.))))
            .child(sep())
            .child(button("fit", "fit", t).px(px(7.)).h(px(22.)).child("Fit").on_click(cx.listener(|v, _, _, cx| {
                v.fit();
                cx.notify();
            })))
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else { return };
        if !press.moved {
            return self.clicked(press.from, cx);
        }
        if press.frame {
            let f = self.drawn_box(&press);
            if f.width >= 8 && f.height >= 8 && self.settled() {
                let taken = |n: &String| self.frame(n).is_some();
                let name = (1..).map(|n| format!("frame-{n}")).find(|n| !taken(n)).unwrap_or_default();
                self.write(Writing::Frame(f), &name);
            }
        }
        cx.notify();
    }
}

fn place_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Canvas => "Designs",
        Kind::System => "Systems",
        Kind::Database => "Databases",
    }
}

/// The canvas's dots, moving with it.
fn dots(from: gpui::Point<f32>, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let first = |v: f32| (v + 10.).rem_euclid(20.);
            let mut y = first(from.y);
            while y < h {
                let mut x = first(from.x);
                while x < w {
                    let dot = Bounds::new(bounds.origin + point(px(x - 0.75), px(y - 0.75)), size(px(1.5), px(1.5)));
                    window.paint_quad(fill(dot, color).corner_radii(px(0.75)));
                    x += 20.;
                }
                y += 20.;
            }
        },
    )
    .absolute()
    .size_full()
}

impl Render for DesignsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        if std::mem::take(&mut self.refocus) {
            let focus = if self.writing.is_some() { &self.typing } else { &self.focus };
            window.focus(focus, cx);
        }
        if self.kept.is_none()
            && self.writing.is_none()
            && !self.busy
            && let Some(place) = self.next.take()
        {
            self.show(place, None, cx);
        }
        self.draw_next(t.bg.l < 0.5, window.scale_factor(), window, cx);
        let (t, area, view) = (&t, self.area.clone(), cx.entity());
        // The canvas's size is known once it is laid out: then what is shown is fitted to it, and drawn.
        let measure = canvas(
            move |bounds, _, cx| {
                if area.replace(bounds) != bounds {
                    let view = view.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |v, cx| {
                            if !v.fitted {
                                v.fit();
                            }
                            cx.notify();
                        })
                    });
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .size_full();
        let empty = match &self.shelf {
            None => Some("Reading designs…".to_owned()),
            Some(Err(why)) => Some(why.clone()),
            Some(Ok(s)) => match (&s.design, &self.slug) {
                (None, Some(slug)) => Some(format!("{slug} is gone: its file was taken away.")),
                (None, None) => Some("No designs here yet. An agent writes one as plain HTML and CSS: mallee design path <name>".into()),
                (Some(d), _) if s.frames.is_empty() => Some(format!("{} lists no frames in its header.", d.slug)),
                _ => None,
            },
        };
        let mut board = div()
            .id("designs-canvas")
            .debug_selector(|| "designs-canvas".into())
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor(match (self.tool, self.press.as_ref().is_some_and(|p| p.moved)) {
                (Tool::Pan, true) => CursorStyle::ClosedHand,
                (Tool::Pan, _) => CursorStyle::OpenHand,
                (Tool::Text, _) => CursorStyle::IBeam,
                (Tool::Frame | Tool::Comment, _) => CursorStyle::Crosshair,
                _ => CursorStyle::Arrow,
            })
            .child(dots(self.at, t.t1.opacity(0.1)))
            .child(measure);
        if let Some(shelf) = self.shelf() {
            board = board.children(shelf.frames.iter().map(|f| self.picture(f, t)));
            if self.kind() == Kind::Canvas {
                board = board.children(shelf.frames.iter().map(|f| self.label(f, t, cx)));
            }
        }
        let outline = |spot: &super::Spot| {
            let f = self.frame(&spot.frame)?;
            let whole = ([0., 0., f.width as f32, f.height as f32], 0.);
            let (place, radius) = self.element(spot).map(|e| (e.at, e.radius)).or(spot.path.is_empty().then_some(whole))?;
            Some(at(self.placed(f, place)).rounded(px(radius * self.zoom)).border_1().border_color(t.tint))
        };
        let editing = matches!(self.writing, Some(Writing::Text(..)));
        board = board
            .children(
                self.hover.as_ref().filter(|h| !editing && self.picked.as_ref() != Some(*h)).and_then(outline).map(|d| d.bg(t.tint_s)),
            )
            .children(self.picked.as_ref().filter(|_| !editing).and_then(outline).map(|d| d.debug_selector(|| "designs-picked".into())))
            .children(self.card(t, cx))
            .children(self.pins().iter().map(|(thread, at)| self.pin(thread, *at, t, cx)).collect::<Vec<_>>())
            .children(self.text_editor(t, cx))
            .children(self.new_frame(t, cx))
            .children(empty.map(|words| div().absolute().size_full().flex().items_center().justify_center().text_color(t.t3).child(words)))
            .children(
                self.missing()
                    .then(|| {
                        let open = button("in-browser", "in-browser", t).text_color(t.tint_t).child("Open in browser");
                        said_over("designs-no-chrome", t)
                            .child("Install Chrome or Chromium to see frames")
                            .child(open.on_click(cx.listener(|v, _, _, cx| v.in_browser(cx))))
                    })
                    .map(|said| div().absolute().top(px(14.)).left_0().right_0().flex().justify_center().child(said)),
            )
            .children(
                self.notice
                    .clone()
                    .map(|words| said_over("designs-notice", t).child(words))
                    .or_else(|| {
                        let kept = self.kept.as_ref()?;
                        let copy = button("copy-kept", "copy-kept", t).text_color(t.tint_t).child("Copy it");
                        Some(
                            said_over("designs-kept", t)
                                .child(div().min_w_0().child(format!("{} Not saved: “{}”", kept.why, kept.words)))
                                .child(copy.on_click(cx.listener(|v, _, _, cx| v.copy_kept(cx)))),
                        )
                    })
                    .map(|said| div().absolute().bottom(px(14.)).left_0().right_0().flex().justify_center().child(said)),
            );
        let board = board
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &gpui::MouseDownEvent, window, cx| {
                    if v.writing.is_none() {
                        window.focus(&v.focus, cx);
                    }
                    v.press = Some(Press {
                        from: e.position,
                        now: e.position,
                        moved: false,
                        frame: v.tool == Tool::Frame && v.design().is_some(),
                    });
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &gpui::MouseMoveEvent, _, cx| {
                let Some(press) = &mut v.press else {
                    let hover =
                        if matches!(v.tool, Tool::Select | Tool::Text | Tool::Comment) { v.hit(v.on_canvas(e.position)) } else { None };
                    if v.hover != hover {
                        v.hover = hover;
                        cx.notify();
                    }
                    return;
                };
                let by = e.position - press.from;
                press.moved |= f32::from(by.x).hypot(by.y.into()) >= 4.;
                if press.moved {
                    let step = e.position - std::mem::replace(&mut press.now, e.position);
                    if !press.frame {
                        v.at = point(v.at.x + f32::from(step.x), v.at.y + f32::from(step.y));
                    }
                    v.hover = None;
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.release(cx)))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.press.as_ref().is_some_and(|p| p.moved) {
                        v.release(cx);
                    }
                    v.press = None;
                }),
            )
            .on_scroll(cx.listener(|v, e: &gpui::ScrollEvent, _, cx| {
                let by = match e.delta {
                    ScrollDelta::Pixels(p) => point(f32::from(p.x), f32::from(p.y)),
                    ScrollDelta::Lines(p) => point(p.x * 40., p.y * 40.),
                };
                if e.modifiers.platform || e.modifiers.control {
                    v.zoom_to(v.zoom * (by.y * 0.01).exp(), v.on_canvas(e.position), cx);
                } else {
                    v.at = point(v.at.x + by.x, v.at.y + by.y);
                    cx.notify();
                }
            }))
            .on_pinch(cx.listener(|v, e: &gpui::PinchEvent, _, cx| v.zoom_to(v.zoom * (1. + e.delta), v.on_canvas(e.position), cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(board)
            .child(self.toolbar(t, cx))
    }
}
