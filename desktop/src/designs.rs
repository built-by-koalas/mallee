//! Designs: the sidebar's Designs place, a project's designs on a canvas. A frame is a picture Chrome draws off
//! the main thread, with where its elements are; everything is read and written through `mallee::design`, as the
//! canvas in the browser does.
mod canvas;

use crate::{
    Shell,
    compose::input::{Field, Input},
};
use gpui::{
    Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Pixels, Point, RenderImage, Task, Window, point,
    prelude::*,
};
use mallee::design::{self, Comment, Design, Designs, Editor, Element, Frame, Kind};
use mallee::readers::thread::id_of;
use std::{
    cell::Cell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// How often a shown canvas checks whether someone wrote to its designs, and who is editing the open one.
const RECHECK: Duration = Duration::from_secs(2);
const EDITORS: Duration = Duration::from_secs(5);

/// Frames drawn at once: each is a Chrome of its own.
const DRAWING: usize = 3;

/// Opens the thread with this short id.
pub(crate) struct OpenThread(pub String);

/// A project by its name and root.
type Place = (String, PathBuf);

/// Draws a frame of a design (its text and folder): `mallee::design::drawn`, or a test's own.
type Draw = fn(&str, &Path, &str, bool, bool) -> Result<(PathBuf, Vec<Element>), String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tool {
    Select,
    Pan,
    Frame,
    Text,
    Comment,
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Design,
    Project,
    More,
    Zoom,
}

/// An element of a frame, on the version of the design it was pointed at in.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    frame: String,
    path: Vec<usize>,
    base: i64,
}

/// What the text field is for.
enum Writing {
    Comment(Spot),
    /// An answer to the thread this comment is in.
    Reply(i64),
    /// An element's text, and the words it had.
    Text(Spot, String),
    /// The name of a frame drawn on the canvas.
    Frame(Frame),
}

/// What was read: the project's designs, and the open one.
#[derive(Default)]
struct Shelf {
    dir: PathBuf,
    listed: Vec<String>,
    design: Option<Design>,
    frames: Vec<Frame>,
    comments: Vec<Comment>,
}

impl Shelf {
    /// The designs of the project at `root` with `slug` open, or the last written; none when nothing changed since
    /// the read that said `seen`. A project without designs is given no folder for them.
    fn read(root: &Path, slug: Option<&str>, seen: &str) -> Result<Option<(String, Self)>, String> {
        let dir = design::repo_dir_in(root).ok_or("Not a git repository, so it keeps no designs.")?;
        if !dir.is_dir() {
            return Ok((seen != "none").then(|| ("none".into(), Self { dir, ..Self::default() })));
        }
        let designs = Designs::open(&dir)?;
        let mut all = designs.list()?;
        let listed: Vec<String> = all.iter().map(|d| d.slug.clone()).collect();
        let open = slug.map_or(Some(0), |s| all.iter().position(|d| d.slug == s)).filter(|&i| i < all.len());
        let design = open.map(|i| all.swap_remove(i));
        let comments = design.as_ref().map_or(Ok(vec![]), |d| designs.comments(Some(&d.slug)))?;
        let stamp = format!(
            "{listed:?} {:?} {:?}",
            design.as_ref().map(|d| (&d.slug, d.version)),
            comments.iter().map(|c| (c.id, c.detached)).collect::<Vec<_>>()
        );
        if stamp == seen {
            return Ok(None);
        }
        let mut frames = design.as_ref().map_or(Ok(vec![]), |d| design::frames(&d.html))?;
        // A name the header gives twice is drawn once.
        let mut names = std::collections::HashSet::new();
        frames.retain(|f| names.insert(f.name.clone()));
        Ok(Some((stamp, Self { dir, listed, design, frames, comments })))
    }
}

/// A frame's picture.
#[derive(Default)]
struct Shot {
    /// The version and scheme it shows; 0 before the first.
    of: (i64, bool),
    png: PathBuf,
    elements: Rc<Vec<Element>>,
    /// The picture at `level` pixels to one of the frame's; dropped while far out of view.
    image: Option<Arc<RenderImage>>,
    level: f32,
    busy: bool,
    again: bool,
    /// The version and scheme that could not be drawn, and why.
    failed: Option<((i64, bool), String)>,
}

/// The smallest picture that is sharp at `scale` screen pixels to one of the frame's.
fn level(scale: f32) -> f32 {
    [0.25, 0.5, 1.].into_iter().find(|l| *l >= scale).unwrap_or(design::DRAWN as f32)
}

/// A drawn frame's picture as gpui takes it, `level` pixels to one of the frame's.
fn load(png: &Path, level: f32) -> Result<Arc<RenderImage>, String> {
    let mut picture = image::open(png).map_err(|e| format!("{}: {e}", png.display()))?.into_rgba8();
    let by = level / design::DRAWN as f32;
    if by < 1. {
        let side = |n: u32| ((n as f32 * by).round() as u32).max(1);
        let (w, h) = picture.dimensions();
        // Weighed by how much each pixel covers, or what is see-through leaves grey edges on what is not.
        for [r, g, b, a] in picture.as_chunks_mut::<4>().0 {
            for c in [r, g, b] {
                *c = (*c as u16 * *a as u16 / 255) as u8;
            }
        }
        picture = image::imageops::resize(&picture, side(w), side(h), image::imageops::FilterType::Triangle);
        for [r, g, b, a] in picture.as_chunks_mut::<4>().0 {
            for c in [r, g, b] {
                *c = (*c as u16 * 255 / (*a).max(1) as u16).min(255) as u8;
            }
        }
    }
    for pixel in picture.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([image::Frame::new(picture)])))
}

/// A press on the canvas: where it was, where the pointer is now, and whether it moved enough to be a drag.
struct Press {
    from: Point<Pixels>,
    now: Point<Pixels>,
    moved: bool,
    /// Draws a frame instead of moving the canvas.
    frame: bool,
}

pub(crate) struct DesignsView {
    place: Place,
    /// The projects its title bar offers.
    pub places: Vec<Place>,
    /// The titles of the threads editing, by their short id.
    pub titles: HashMap<String, String>,
    /// The design asked for; none is the last written.
    slug: Option<String>,
    shelf: Option<Result<Shelf, String>>,
    shots: HashMap<String, Shot>,
    /// Changes with the design shown, so a picture of the one before is not taken for its.
    turn: u64,
    draw: Draw,
    editors: Vec<Editor>,
    /// A point (x, y) of the design is at `at + (x, y) · zoom` on the canvas.
    at: Point<f32>,
    zoom: f32,
    fitted: bool,
    /// The canvas as last laid out.
    area: Rc<Cell<Bounds<Pixels>>>,
    tool: Tool,
    press: Option<Press>,
    hover: Option<Spot>,
    picked: Option<Spot>,
    /// A comment of the thread shown beside its pin.
    open: Option<i64>,
    writing: Option<Writing>,
    input: Input,
    /// The version an edit was saved as: its words stay up until that is drawn.
    saved: Option<i64>,
    focus: FocusHandle,
    typing: FocusHandle,
    /// Focus the field (or the canvas) when next drawn.
    refocus: bool,
    busy: bool,
    menu: Option<Menu>,
    /// What was done, or why not.
    notice: Option<String>,
    watching: Option<[Task<()>; 2]>,
}

impl EventEmitter<OpenThread> for DesignsView {}

impl DesignsView {
    fn new(place: Place, cx: &mut Context<Self>) -> Self {
        Self {
            place,
            places: vec![],
            titles: HashMap::new(),
            slug: None,
            shelf: None,
            shots: HashMap::new(),
            turn: 0,
            draw: design::drawn,
            editors: vec![],
            at: point(0., 0.),
            zoom: 1.,
            fitted: false,
            area: Rc::default(),
            tool: Tool::Select,
            press: None,
            hover: None,
            picked: None,
            open: None,
            writing: None,
            input: Input::default(),
            saved: None,
            focus: cx.focus_handle(),
            typing: cx.focus_handle(),
            refocus: true,
            busy: false,
            menu: None,
            notice: None,
            watching: None,
        }
    }

    fn shelf(&self) -> Option<&Shelf> {
        self.shelf.as_ref()?.as_ref().ok()
    }

    fn design(&self) -> Option<&Design> {
        self.shelf()?.design.as_ref()
    }

    fn kind(&self) -> Kind {
        self.design().map_or(Kind::Canvas, |d| design::kind(&d.slug).0)
    }

    /// Reads the designs now and whenever they change, and who edits the open one, until the place is left.
    fn watch(&mut self, cx: &mut Context<Self>) {
        let root = self.place.1.clone();
        let read = cx.spawn(async move |this, cx| {
            let mut seen = String::new();
            while let Ok(slug) = this.read_with(cx, |v, _| v.slug.clone()) {
                let (root, last) = (root.clone(), seen.clone());
                let shelf = match cx.background_spawn(async move { Shelf::read(&root, slug.as_deref(), &last) }).await {
                    Ok(Some((stamp, shelf))) => {
                        seen = stamp;
                        Some(Ok(shelf))
                    }
                    Ok(None) => None,
                    Err(error) => {
                        seen.clear();
                        Some(Err(error))
                    }
                };
                if let Some(shelf) = shelf
                    && this.update(cx, |v, cx| v.take(shelf, cx)).is_err()
                {
                    break;
                }
                cx.background_executor().timer(RECHECK).await;
            }
        });
        let root = self.place.1.clone();
        let editors = cx.spawn(async move |this, cx| {
            while let Ok(open) = this.read_with(cx, |v, _| v.design().map(|d| (d.slug.clone(), d.html.clone()))) {
                if let Some((slug, html)) = open {
                    let (at, of) = (root.clone(), slug.clone());
                    let read = cx.background_spawn(async move {
                        let root = at.to_string_lossy();
                        let trees: Vec<String> = mallee::alone::worktrees(&root).into_iter().map(|w| w.path).collect();
                        design::editing(&of, &html, &mallee::readers::thread::under(&root, &trees))
                    });
                    let editors = read.await;
                    let shown = this.update(cx, |v, cx| {
                        if v.design().is_some_and(|d| d.slug == slug) && v.editors != editors {
                            v.editors = editors;
                            cx.notify();
                        }
                    });
                    if shown.is_err() {
                        break;
                    }
                    cx.background_executor().timer(EDITORS).await;
                } else {
                    cx.background_executor().timer(RECHECK / 4).await;
                }
            }
        });
        self.watching = Some([read, editors]);
    }

    fn take(&mut self, shelf: Result<Shelf, String>, cx: &mut Context<Self>) {
        self.shelf = Some(shelf);
        let design = self.design().map(|d| (d.slug.clone(), d.version));
        if let Some((slug, version)) = design {
            // The last written, once shown, stays the one shown.
            self.slug = Some(slug);
            // What was picked on another version may be another element now.
            self.picked.take_if(|p| p.base != version);
        }
        if let Some(id) = self.open
            && self.thread_of(id).is_none()
            && !self.busy
        {
            if matches!(self.writing, Some(Writing::Reply(_))) {
                self.notice = Some("That thread was resolved meanwhile.".into());
                self.writing = None;
            }
            self.open = None;
        }
        if !self.fitted {
            self.fit();
        }
        cx.notify();
    }

    /// One write to the designs off the main thread, then what follows from it. One at a time.
    fn act<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Designs) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.shelf().map(|s| s.dir.clone()).filter(|_| !self.busy) else { return };
        self.busy = true;
        let (done, turn) = (cx.background_spawn(async move { work(&mut Designs::open(&dir)?) }), self.turn);
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |view, cx| {
                view.busy = false;
                match done {
                    Ok(done) if view.turn == turn => then(view, done),
                    Ok(_) => {}
                    // The words typed stay in the field: the element is clicked again.
                    Err(error) if error.contains(" now, not ") => {
                        view.notice = Some("The design changed meanwhile: click there again, your text comes with you.".into());
                    }
                    Err(error) => view.notice = Some(error),
                }
                if view.watching.is_some() {
                    view.watch(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether what is being written can be left: words not sent stay, and say so.
    fn settled(&mut self) -> bool {
        let draft = self.saved.is_none() && !matches!(self.writing, None | Some(Writing::Frame(_)));
        if self.busy || draft && !self.input.buf.text.trim().is_empty() {
            self.notice = Some("Send or cancel what you are writing first.".into());
            // The click took the keyboard from the field.
            self.refocus = true;
            return false;
        }
        self.stop_writing();
        true
    }

    fn stop_writing(&mut self) {
        (self.writing, self.saved, self.refocus) = (None, None, true);
        self.input = Input::default();
    }

    fn write(&mut self, writing: Writing, words: &str) {
        self.input = Input::default();
        self.input.replace(None, words);
        (self.writing, self.saved, self.refocus) = (Some(writing), None, true);
    }

    fn show(&mut self, place: Place, slug: Option<String>, cx: &mut Context<Self>) {
        self.menu = None;
        if self.settled() && (place != self.place || slug != self.slug) {
            (self.place, self.slug, self.shelf) = (place, slug, None);
            self.turn += 1;
            for image in self.shots.drain().filter_map(|(_, s)| s.image) {
                cx.drop_image(image, None);
            }
            (self.editors, self.open, self.picked, self.hover, self.notice) = (vec![], None, None, None, None);
            self.fitted = false;
            self.watch(cx);
        }
        cx.notify();
    }

    // ---- where things are ----

    /// All frames in view, with room beside them for a comment.
    fn fit(&mut self) {
        let size = self.area.get().size;
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let Some(shelf) = self.shelf().filter(|s| !s.frames.is_empty() && w > 0.) else { return };
        let edge = |of: fn(&Frame) -> f32| shelf.frames.iter().map(of);
        let (x0, y0) = (edge(|f| f.x as f32).fold(f32::MAX, f32::min), edge(|f| f.y as f32).fold(f32::MAX, f32::min));
        let wide = edge(|f| f.x as f32 + f.width as f32).fold(f32::MIN, f32::max) - x0;
        let high = edge(|f| f.y as f32 + f.height as f32).fold(f32::MIN, f32::max) - y0;
        // Around a canvas's frames: their names above them. A diagram is the canvas itself.
        let (side, top, bottom) = if self.kind() == Kind::Canvas { (64., 88., 62.) } else { (0., 0., 0.) };
        let beside = if self.kind() == Kind::Canvas && !shelf.comments.is_empty() { canvas::BESIDE } else { 0. };
        let zoom = ((w - 2. * side - beside) / wide).min((h - top - bottom) / high).clamp(0.05, 1.);
        self.zoom = zoom;
        self.at =
            point(((w - beside - wide * zoom) / 2.).round() - x0 * zoom, (top + (h - top - bottom - high * zoom) / 2.).round() - y0 * zoom);
        self.fitted = true;
    }

    fn zoom_to(&mut self, zoom: f32, around: Point<f32>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(0.05, 8.);
        let by = zoom / self.zoom;
        self.at = point(around.x - (around.x - self.at.x) * by, around.y - (around.y - self.at.y) * by);
        self.zoom = zoom;
        self.hover = None;
        cx.notify();
    }

    fn middle(&self) -> Point<f32> {
        let size = self.area.get().size;
        point(f32::from(size.width) / 2., f32::from(size.height) / 2.)
    }

    /// A point of the window on the canvas.
    fn on_canvas(&self, p: Point<Pixels>) -> Point<f32> {
        let p = p - self.area.get().origin;
        point(f32::from(p.x), f32::from(p.y))
    }

    /// A box of a frame on the canvas: left, top, width, height.
    fn placed(&self, f: &Frame, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let z = self.zoom;
        [self.at.x + (f.x as f32 + x) * z, self.at.y + (f.y as f32 + y) * z, w * z, h * z]
    }

    fn frame(&self, name: &str) -> Option<&Frame> {
        self.shelf()?.frames.iter().find(|f| f.name == name)
    }

    /// The element of the drawn frame under a point of the canvas.
    // ponytail: the last in the text that covers the point, as most pages paint; z-index and clipping are not read
    fn hit(&self, p: Point<f32>) -> Option<Spot> {
        let inside = |[x, y, w, h]: [f32; 4]| p.x >= x && p.x < x + w && p.y >= y && p.y < y + h;
        let f = self.shelf()?.frames.iter().rev().find(|f| inside(self.placed(f, [0., 0., f.width as f32, f.height as f32])))?;
        let shot = self.shots.get(&f.name).filter(|s| s.of.0 > 0)?;
        let e = shot.elements.iter().rev().find(|e| inside(self.placed(f, e.at)))?;
        Some(Spot { frame: f.name.clone(), path: e.path.clone(), base: shot.of.0 })
    }

    /// The element a spot is on, while the version it was seen in is the one drawn.
    fn element(&self, spot: &Spot) -> Option<&Element> {
        self.shots.get(&spot.frame).filter(|s| s.of.0 == spot.base)?.elements.iter().find(|e| e.path == spot.path)
    }

    /// Each step's element on the way to a spot, as Chrome named it.
    fn way(&self, spot: &Spot) -> Vec<Option<String>> {
        let name = |k| self.element(&Spot { path: spot.path[..k].to_vec(), ..spot.clone() }).map(|e| e.name.clone());
        (1..=spot.path.len()).map(name).collect()
    }

    fn threads(&self) -> Vec<Vec<&Comment>> {
        self.shelf().map_or(vec![], |s| design::threads(&s.comments))
    }

    fn thread_of(&self, id: i64) -> Option<Vec<&Comment>> {
        self.threads().into_iter().find(|t| t.iter().any(|c| c.id == id))
    }

    // ---- pictures ----

    /// Draws the frames in or near view that are not drawn as they are now, a few at a time.
    fn draw_next(&mut self, dark: bool, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(shelf)) = &self.shelf else { return };
        let Some(design) = &shelf.design else { return };
        let want = (design.version, dark && self.kind() != Kind::Canvas);
        let sharp = level(self.zoom * scale);
        let area = self.area.get().size;
        let (w, h) = (f32::from(area.width), f32::from(area.height));
        let mut busy = self.shots.values().filter(|s| s.busy).count();
        let mut work = vec![];
        for f in &shelf.frames {
            let [x, y, fw, fh] = self.placed(f, [0., 0., f.width as f32, f.height as f32]);
            // Within half a canvas of it, so moving a little finds them drawn.
            let near = x < w * 1.5 && x + fw > -w / 2. && y < h * 1.5 && y + fh > -h / 2.;
            work.push((f.name.clone(), near));
        }
        let (html, dir) = (design.html.clone(), self.folder(design, shelf));
        for (name, near) in work {
            let shot = self.shots.entry(name.clone()).or_default();
            if !near {
                if let Some(image) = shot.image.take() {
                    cx.drop_image(image, Some(window));
                }
                continue;
            }
            if shot.busy || busy >= DRAWING {
                continue;
            }
            let failed = shot.failed.as_ref().is_some_and(|(of, _)| *of == want);
            let redraw = shot.again || shot.of != want && !failed;
            if !redraw && (failed || shot.image.is_some() && shot.level == sharp) {
                continue;
            }
            (shot.busy, busy) = (true, busy + 1);
            let again = std::mem::take(&mut shot.again);
            let had = (shot.png.clone(), shot.image.is_some() && shot.level == sharp);
            let elements = (!redraw).then(|| shot.elements.as_ref().clone());
            let (html, dir, draw, turn, frame) = (html.clone(), dir.clone(), self.draw, self.turn, name.clone());
            let done = cx.background_spawn(async move {
                let (png, elements) = match elements {
                    Some(elements) => (had.0.clone(), elements),
                    None => draw(&html, &dir, &frame, want.1, again)?,
                };
                // The same picture at the same size: kept.
                let image = if had.1 && png == had.0 && !again { None } else { Some(load(&png, sharp)?) };
                Ok((png, elements, image))
            });
            cx.spawn(async move |this, cx| {
                let done: Result<_, String> = done.await;
                this.update(cx, |view, cx| {
                    if view.turn != turn {
                        return;
                    }
                    let Some(shot) = view.shots.get_mut(&name) else { return };
                    shot.busy = false;
                    match done {
                        Ok((png, elements, image)) => {
                            (shot.of, shot.png, shot.elements, shot.failed) = (want, png, Rc::new(elements), None);
                            if let Some(image) = image {
                                shot.level = sharp;
                                if let Some(old) = shot.image.replace(image) {
                                    cx.drop_image(old, None);
                                }
                            }
                        }
                        Err(why) => shot.failed = Some((want, why)),
                    }
                    // The frame edited, not one drawn beside it.
                    let edited = matches!(&view.writing, Some(Writing::Text(s, _)) if s.frame == name);
                    if edited && view.saved.is_some_and(|v| v <= want.0) {
                        view.stop_writing();
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// The folder a design's file is in, which its relative addresses start from.
    fn folder(&self, design: &Design, shelf: &Shelf) -> PathBuf {
        shelf.dir.join(&design.slug).parent().map_or_else(|| shelf.dir.clone(), Path::to_path_buf)
    }

    fn draw_again(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        for shot in self.shots.values_mut() {
            (shot.again, shot.failed) = (true, None);
        }
        cx.notify();
    }

    // ---- what a person does ----

    fn use_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        (self.tool, self.hover) = (tool, None);
        cx.notify();
    }

    fn clicked(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        (self.menu, self.notice) = (None, None);
        cx.notify();
        // A click elsewhere keeps an edited text; the next click edits another.
        if self.saved.is_none() && matches!(self.writing, Some(Writing::Text(..))) {
            return self.send(cx);
        }
        let spot = self.hit(self.on_canvas(p));
        match self.tool {
            Tool::Pan | Tool::Frame => {}
            Tool::Select => {
                if self.settled() {
                    (self.picked, self.open) = (spot, None);
                }
            }
            Tool::Text => {
                if self.settled() {
                    self.edit_text(spot);
                }
            }
            Tool::Comment => {
                // A comment being written goes along to the element clicked now.
                let words = if matches!(self.writing, Some(Writing::Comment(_))) && !self.busy {
                    std::mem::take(&mut self.input.buf.text)
                } else if self.settled() {
                    String::new()
                } else {
                    return;
                };
                self.open = None;
                match spot {
                    Some(spot) => {
                        self.picked = Some(spot.clone());
                        self.write(Writing::Comment(spot), &words);
                    }
                    None if !words.trim().is_empty() => self.input.buf.text = words,
                    None => self.stop_writing(),
                }
            }
        }
    }

    fn edit_text(&mut self, spot: Option<Spot>) {
        let Some(spot) = spot else { return };
        match self.element(&spot).and_then(|e| e.text.as_ref()).map(|t| t.words.clone()) {
            Some(words) => {
                self.picked = Some(spot.clone());
                self.write(Writing::Text(spot, words.clone()), &words);
            }
            None => self.notice = Some("Only an element holding text alone is edited here: click the text itself.".into()),
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.saved.is_some() {
            return;
        }
        let words = self.input.buf.text.trim_matches([' ', '\t', '\n', '\r', '\x0c']).to_owned();
        let (Some(writing), Some(design)) = (&self.writing, self.design()) else { return };
        let slug = design.slug.clone();
        cx.notify();
        match writing {
            Writing::Text(_, was) if words == *was => self.stop_writing(),
            _ if words.trim().is_empty() => {
                self.notice = Some(match writing {
                    Writing::Text(..) => "A text cannot be empty: there would be nothing left to click on.".into(),
                    _ => "Say something first.".into(),
                });
            }
            Writing::Reply(id) => {
                let id = *id;
                self.act(move |d| d.reply(&slug, id, &words, "you"), |v, _| v.stop_writing(), cx);
            }
            Writing::Comment(spot) => {
                let (spot, way) = (spot.clone(), self.way(spot));
                let html = design.html.clone();
                self.act(
                    move |d| {
                        design::same_way(&html, &spot.frame, &spot.path, &way)?;
                        d.comment(&slug, &spot.frame, &spot.path, &words, "you", spot.base)
                    },
                    |v, id| {
                        v.stop_writing();
                        (v.open, v.picked, v.tool) = (Some(id), None, Tool::Select);
                    },
                    cx,
                );
            }
            Writing::Text(spot, was) => {
                let (spot, was, way) = (spot.clone(), was.clone(), self.way(spot));
                let html = design.html.clone();
                self.act(
                    move |d| {
                        design::same_way(&html, &spot.frame, &spot.path, &way)?;
                        d.set_text(&slug, &spot.frame, &spot.path, &was, &words, "you", spot.base)
                    },
                    |v, design| v.saved = Some(design.version),
                    cx,
                );
            }
            Writing::Frame(frame) => {
                let (frame, base) = (Frame { name: words, ..frame.clone() }, design.version);
                self.act(
                    move |d| d.add_frame(&slug, &frame, "you", base),
                    |v, _| {
                        v.stop_writing();
                        v.tool = Tool::Select;
                    },
                    cx,
                );
            }
        }
    }

    /// Resolves the whole thread a comment is in; one an agent resolved already is passed over.
    fn resolve(&mut self, id: i64, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self.thread_of(id).unwrap_or_default().iter().map(|c| c.id).collect();
        if !self.settled() {
            return cx.notify();
        }
        self.act(
            move |d| {
                for id in ids {
                    d.resolve(id).ok();
                }
                Ok(())
            },
            |v, _| v.open = None,
            cx,
        );
    }

    /// What the title bar's Copy takes: a diagram's own source, else the picked element as HTML.
    fn copied(&self) -> (&'static str, Option<String>) {
        let Some(design) = self.design() else { return ("HTML", None) };
        if let Some((what, text)) = design::source(&design.html).filter(|_| self.kind() != Kind::Canvas) {
            return (what, Some(text));
        }
        let html = self.picked.as_ref().and_then(|p| design::element_html(&design.html, &p.frame, &p.path));
        ("HTML", html)
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let (what, text) = self.copied();
        self.notice = Some(match text {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                format!("Copied as {what}")
            }
            None => "Select an element to copy first.".into(),
        });
        cx.notify();
    }

    fn escape(&mut self) {
        self.notice = None;
        if self.menu.take().is_some() {
            return;
        }
        if self.writing.is_some() {
            if !self.busy {
                self.stop_writing();
            }
        } else if self.open.take().is_none() {
            self.picked = None;
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, m) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        let typing = self.writing.is_some() && self.typing.is_focused(window);
        if typing && self.input.marked.is_some() {
            return;
        }
        let secondary = if cfg!(target_os = "macos") { m.platform } else { m.control };
        match key {
            "escape" if !m.modified() => self.escape(),
            "enter" if typing && !m.modified() => {
                if !event.is_held {
                    self.send(cx);
                }
            }
            _ if typing => {
                if !self.editable() || !self.input.edit(event, cx) {
                    return;
                }
                self.edited(window, cx);
            }
            "c" if secondary && !m.shift && !m.alt => self.copy(cx),
            _ if m.platform || m.control || m.alt => return,
            "v" => self.use_tool(Tool::Select, cx),
            "h" => self.use_tool(Tool::Pan, cx),
            "f" if self.kind() == Kind::Canvas => self.use_tool(Tool::Frame, cx),
            "t" => self.use_tool(Tool::Text, cx),
            "c" => self.use_tool(Tool::Comment, cx),
            "!" => self.fit(),
            "1" if m.shift => self.fit(),
            ")" => self.zoom_to(1., self.middle(), cx),
            "0" if m.shift => self.zoom_to(1., self.middle(), cx),
            "+" | "=" => self.zoom_to(self.zoom * 1.25, self.middle(), cx),
            "-" => self.zoom_to(self.zoom * 0.8, self.middle(), cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Field for DesignsView {
    fn input(&self) -> &Input {
        &self.input
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.typing
    }
    fn editable(&self) -> bool {
        self.writing.is_some() && !self.busy && self.saved.is_none()
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.typing);
        cx.notify();
    }
}

impl Shell {
    /// The sidebar's Designs: the designs of the project it shows, or those left open.
    pub(crate) fn open_designs(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.project().map(|p| (p.name().to_owned(), PathBuf::from(&p.root))) else { return };
        self.leave_new_thread(cx);
        let view = self.designs.get_or_insert_with(|| {
            let view = cx.new(|cx| DesignsView::new(place.clone(), cx));
            cx.subscribe(&view, |shell, _, OpenThread(id): &OpenThread, cx| shell.open_editor(id, cx)).detach();
            cx.observe(&view, |_, _, cx| cx.notify()).detach();
            view
        });
        if !self.in_designs {
            (self.in_designs, self.in_notes) = (true, false);
            view.update(cx, |v, cx| {
                let slug = v.slug.clone().filter(|_| v.place == place);
                v.show(place, slug, cx);
                v.refocus = true;
                v.watch(cx);
            });
        }
        cx.notify();
    }

    /// Back to the thread; the canvas stays as it is, and nothing is read for it meanwhile.
    pub(crate) fn leave_designs(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.in_designs)
            && let Some(view) = &self.designs
        {
            view.update(cx, |v, _| v.watching = None);
            cx.notify();
        }
    }

    /// The thread of an agent seen editing.
    fn open_editor(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut found = None;
        if let Some(data) = &self.data {
            data.each(&mut |t| {
                if found.is_none() && id_of(&t.head.conv) == id {
                    found = Some((t.project, t.key()));
                }
            });
            let list = found.as_ref().and_then(|(p, _)| data.projects.get((*p)?)).map(|p| p.root.clone());
            if let Some((_, key)) = found {
                self.go_thread(list, key, cx);
            }
        }
    }

    /// The canvas, while Designs is open, told the projects and the titles of the threads editing.
    pub(crate) fn designs_place(&mut self, cx: &mut Context<Self>) -> Option<Entity<DesignsView>> {
        let view = self.designs.clone().filter(|_| self.in_designs)?;
        let data = self.data.as_ref()?;
        let mut titles = HashMap::new();
        for id in view.read(cx).editors.iter().map(|e| &e.thread) {
            data.each(&mut |t| {
                if id_of(&t.head.conv) == *id {
                    titles.insert(id.clone(), t.title().to_owned());
                }
            });
        }
        let places = data.projects.iter().map(|p| (p.name().to_owned(), PathBuf::from(&p.root))).collect();
        view.update(cx, |v, _| (v.places, v.titles) = (places, titles));
        Some(view)
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_OPEN=designs`: opens Designs and does what `MALLEE_DESKTOP_KEYS` says, one step a second:
    /// "design:name", "click:words" (the element that says them), "at:x,y" (in the first frame), "pin" (the first thread's), "reply", "type:words"
    /// or "key:t". Then saves `MALLEE_DESKTOP_SHOT` where gpui can render to an image, or waits to be grabbed, and quits.
    pub(crate) fn proof_designs(&mut self, cx: &mut Context<Self>) -> bool {
        if std::env::var("MALLEE_DESKTOP_OPEN").as_deref() != Ok("designs") {
            return false;
        }
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            wait(1500).await;
            this.update(cx, |s, cx| s.open_designs(cx)).ok();
            let Ok(Some(view)) = this.read_with(cx, |s, _| s.designs.clone()) else { return };
            let drawn = |v: &DesignsView| {
                let done = |f: &Frame| {
                    v.shots.get(&f.name).is_some_and(|s| !s.busy && (s.failed.is_some() || Some(s.of.0) == v.design().map(|d| d.version)))
                };
                v.shelf().is_some_and(|s| s.frames.iter().all(done))
            };
            let steps = std::env::var("MALLEE_DESKTOP_KEYS").unwrap_or_default();
            for step in std::iter::once("").chain(steps.split(';')) {
                let press = |cx: &mut gpui::AsyncApp, key: &str| {
                    let stroke = gpui::Keystroke::parse_with_os(key, cx.update(|cx| cx.platform_info().os)).expect("key");
                    window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                };
                let act = |cx: &mut gpui::AsyncApp, f: &dyn Fn(&mut DesignsView, &mut Context<DesignsView>)| view.update(cx, f);
                match step.split_once(':') {
                    Some(("type", words)) => {
                        for c in words.chars() {
                            press(cx, &if c == ' ' { "space".into() } else { c.to_string() });
                            wait(40).await;
                        }
                    }
                    Some(("key", key)) => press(cx, key),
                    Some(("design", slug)) => act(cx, &|v, cx| v.show(v.place.clone(), Some(slug.into()), cx)),
                    Some(("at", place)) => act(cx, &|v, cx| {
                        let n: Vec<f32> = place.split(',').filter_map(|n| n.parse().ok()).collect();
                        let Some(f) = v.shelf().and_then(|s| s.frames.first()) else { return };
                        let [x, y, ..] = v.placed(f, [n[0], n[1], 0., 0.]);
                        v.clicked(v.area.get().origin + point(gpui::px(x), gpui::px(y)), cx);
                    }),
                    Some(("click", words)) => act(cx, &|v, cx| {
                        let says = |e: &&Element| e.text.as_ref().is_some_and(|t| t.words.starts_with(words));
                        let found = v.shelf().and_then(|s| {
                            s.frames.iter().find_map(|f| {
                                let e = v.shots.get(&f.name)?.elements.iter().find(says)?;
                                Some(v.placed(f, e.at))
                            })
                        });
                        let Some([x, y, ..]) = found else { return eprintln!("nothing says {words}") };
                        v.clicked(v.area.get().origin + point(gpui::px(x + 2.), gpui::px(y + 2.)), cx);
                    }),
                    _ => act(cx, &|v, cx| match step {
                        "pin" => {
                            v.open = v.shelf().and_then(|s| s.comments.first()).map(|c| c.id);
                            cx.notify();
                        }
                        "reply" => {
                            v.write(Writing::Reply(v.open.unwrap_or_default()), "");
                            cx.notify();
                        }
                        "" => {}
                        step => eprintln!("no step {step}"),
                    }),
                }
                wait(1000).await;
                for _ in 0..100 {
                    if view.read_with(cx, |v, _| drawn(v)) {
                        break;
                    }
                    wait(100).await;
                }
            }
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    if let (Ok(image), Some(path)) = (w.render_to_image(), std::env::var_os("MALLEE_DESKTOP_SHOT")) {
                        image.save(path).expect("save");
                    }
                })
                .ok();
            eprintln!("ready");
            wait(9000).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests;
