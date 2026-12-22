use crate::{Theme, catalog::State};
use gpui::{
    Animation, AnimationExt, Div, Image, ImageFormat, RenderImage, Rgba, Role, Stateful,
    SvgRenderer, div, img, prelude::*, px, rgb,
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const FRAME_PX: usize = 128;
const FRAME_MS: u64 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Strip {
    Idle,
    Start,
    Think,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StripCounts {
    pub start: usize,
    pub think: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Rest,
    Working { elapsed_ms: u64 },
    Ending { elapsed_ms: u64 },
}

struct StripFrames {
    dark: Vec<Arc<RenderImage>>,
    light: Vec<Arc<RenderImage>>,
}

impl StripFrames {
    fn for_light(&self, light: bool) -> &[Arc<RenderImage>] {
        if light { &self.light } else { &self.dark }
    }
}

struct KoalaStrips {
    idle: StripFrames,
    start: StripFrames,
    think: StripFrames,
    end: StripFrames,
}

impl KoalaStrips {
    fn get(&self, strip: Strip) -> &StripFrames {
        match strip {
            Strip::Idle => &self.idle,
            Strip::Start => &self.start,
            Strip::Think => &self.think,
            Strip::End => &self.end,
        }
    }

    fn counts(&self) -> StripCounts {
        StripCounts {
            start: self.start.dark.len(),
            think: self.think.dark.len(),
            end: self.end.dark.len(),
        }
    }
}

#[derive(Default)]
struct KoalaMotion {
    working: bool,
    started: Option<Instant>,
    ending: Option<Instant>,
}

/// Cuts a two-row strip PNG (top dark, bottom light, `FRAME_PX` square frames) once.
fn cut_strip(png: &[u8], renderer: &SvgRenderer) -> StripFrames {
    let empty = || StripFrames { dark: vec![], light: vec![] };
    let Ok(sheet) = Image::from_bytes(ImageFormat::Png, png.to_vec()).to_image_data(renderer.clone()) else {
        return empty();
    };
    let size = sheet.size(0);
    let (w, h) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
    let Some(pixels) = sheet.as_bytes(0) else {
        return empty();
    };
    if w == 0 || !w.is_multiple_of(FRAME_PX) || h != FRAME_PX * 2 || pixels.len() != w * h * 4 {
        return empty();
    }
    let count = w / FRAME_PX;
    let slice_row = |row_y: usize| -> Vec<Arc<RenderImage>> {
        (0..count)
            .filter_map(|i| {
                let mut frame = Vec::with_capacity(FRAME_PX * FRAME_PX * 4);
                for y in 0..FRAME_PX {
                    let start = ((row_y + y) * w + i * FRAME_PX) * 4;
                    frame.extend_from_slice(&pixels[start..start + FRAME_PX * 4]);
                }
                let buffer = image::RgbaImage::from_raw(FRAME_PX as u32, FRAME_PX as u32, frame)?;
                Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
            })
            .collect()
    };
    StripFrames { dark: slice_row(0), light: slice_row(FRAME_PX) }
}

static KOALA: LazyLock<KoalaStrips> = LazyLock::new(|| {
    let renderer = SvgRenderer::new(Arc::new(()));
    KoalaStrips {
        idle: cut_strip(include_bytes!("../icons/koala-small-idle.png"), &renderer),
        start: cut_strip(include_bytes!("../icons/koala-small-think-start.png"), &renderer),
        think: cut_strip(include_bytes!("../icons/koala-small-think.png"), &renderer),
        end: cut_strip(include_bytes!("../icons/koala-small-think-end.png"), &renderer),
    }
});

static KOALA_MOTION: LazyLock<Mutex<KoalaMotion>> = LazyLock::new(|| Mutex::new(KoalaMotion::default()));

/// Which strip and frame to show for koala's sidebar row, and whether an animation should run.
pub(crate) fn koala_frame(
    phase: Phase,
    counts: StripCounts,
    reduce_motion: bool,
    on_screen: bool,
) -> (Strip, usize, bool) {
    if reduce_motion || !on_screen {
        return (Strip::Idle, 0, false);
    }
    match phase {
        Phase::Rest => (Strip::Idle, 0, false),
        Phase::Working { elapsed_ms } => {
            let step = (elapsed_ms / FRAME_MS) as usize;
            if step < counts.start {
                (Strip::Start, step, true)
            } else if counts.think > 0 {
                (Strip::Think, (step - counts.start) % counts.think, true)
            } else {
                (Strip::Idle, 0, false)
            }
        }
        Phase::Ending { elapsed_ms } => {
            let step = (elapsed_ms / FRAME_MS) as usize;
            if step < counts.end {
                (Strip::End, step, true)
            } else {
                (Strip::Idle, 0, false)
            }
        }
    }
}

fn next_phase(
    state: &mut KoalaMotion,
    working: bool,
    counts: StripCounts,
    animate: bool,
    now: Instant,
) -> Phase {
    if !animate {
        state.working = working;
        state.started = None;
        state.ending = None;
        return Phase::Rest;
    }
    if working {
        if !state.working || state.started.is_none() {
            state.working = true;
            state.started = Some(now);
            state.ending = None;
        }
        let started = state.started.unwrap_or(now);
        return Phase::Working { elapsed_ms: now.saturating_duration_since(started).as_millis() as u64 };
    }
    if state.working {
        state.working = false;
        state.started = None;
        state.ending = (counts.end > 0).then_some(now);
    }
    if let Some(ended) = state.ending {
        let elapsed_ms = now.saturating_duration_since(ended).as_millis() as u64;
        if (elapsed_ms / FRAME_MS) as usize < counts.end {
            return Phase::Ending { elapsed_ms };
        }
        state.ending = None;
    }
    Phase::Rest
}

/// First frame of the small idle koala, still (sign-in).
pub(crate) fn koala_still(size: f32, t: &Theme) -> Div {
    let slot = div().flex_none().size(px(size)).debug_selector(|| "icon-mallee".into());
    match KOALA.idle.for_light(t.bg.l >= 0.5).first() {
        Some(image) => slot.child(img(image.clone()).size_full()),
        None => agent_icon("koala", size, t),
    }
}

/// Small koala on its idle strip (first page), still when reduced motion is on.
pub(crate) fn koala_idle(size: f32, t: &Theme, reduce_motion: bool) -> Div {
    let light = t.bg.l >= 0.5;
    let frames = KOALA.idle.for_light(light);
    if reduce_motion || frames.len() <= 1 {
        return koala_still(size, t);
    }
    let count = frames.len();
    let duration = Duration::from_millis(count as u64 * FRAME_MS);
    div()
        .flex_none()
        .size(px(size))
        .debug_selector(|| "icon-mallee".into())
        .child(
            div().size_full().with_animation(
                "koala-idle",
                Animation::new(duration).repeat_synced().with_steps(count),
                move |d, phase| {
                    let i = ((phase * count as f32) as usize).min(count - 1);
                    match KOALA.idle.for_light(light).get(i) {
                        Some(image) => d.child(img(image.clone()).size_full()),
                        None => d,
                    }
                },
            ),
        )
}

/// Koala's sidebar row: still at rest, off screen or with reduced motion; start then think while working; end once.
pub(crate) fn koala_row(size: f32, working: bool, on_screen: bool, reduce_motion: bool, t: &Theme) -> Div {
    let light = t.bg.l >= 0.5;
    let counts = KOALA.counts();
    let now = Instant::now();
    let phase = {
        let mut state = KOALA_MOTION.lock().unwrap_or_else(|e| e.into_inner());
        next_phase(&mut state, working, counts, !reduce_motion && on_screen, now)
    };
    let (_, _, animate) = koala_frame(phase, counts, reduce_motion, on_screen);
    if !animate {
        return koala_still(size, t);
    }
    let slot = div().flex_none().size(px(size)).debug_selector(|| "icon-mallee".into());
    match phase {
        Phase::Working { elapsed_ms } => {
            let started = now.checked_sub(Duration::from_millis(elapsed_ms)).unwrap_or(now);
            let period = counts.think.max(1);
            let duration = Duration::from_millis(period as u64 * FRAME_MS);
            slot.child(
                div().size_full().with_animation(
                    "koala-row-work",
                    Animation::new(duration).repeat_synced().with_steps(period),
                    move |d, _| {
                        let ms = Instant::now().saturating_duration_since(started).as_millis() as u64;
                        let (strip, idx, _) = koala_frame(Phase::Working { elapsed_ms: ms }, counts, false, true);
                        let list = KOALA.get(strip).for_light(light);
                        match list.get(idx).or_else(|| list.first()) {
                            Some(image) => d.child(img(image.clone()).size_full()),
                            None => d,
                        }
                    },
                ),
            )
        }
        Phase::Ending { elapsed_ms } => {
            let ended = now.checked_sub(Duration::from_millis(elapsed_ms)).unwrap_or(now);
            let count = counts.end.max(1);
            let duration = Duration::from_millis(count as u64 * FRAME_MS);
            slot.child(
                div().size_full().with_animation(
                    "koala-row-end",
                    Animation::new(duration).with_steps(count),
                    move |d, _| {
                        let ms = Instant::now().saturating_duration_since(ended).as_millis() as u64;
                        let (strip, idx, _) = koala_frame(Phase::Ending { elapsed_ms: ms }, counts, false, true);
                        let list = KOALA.get(strip).for_light(light);
                        match list.get(idx).or_else(|| list.first()) {
                            Some(image) => d.child(img(image.clone()).size_full()),
                            None => d,
                        }
                    },
                ),
            )
        }
        Phase::Rest => koala_still(size, t),
    }
}

/// An agent's logo as the desktop draws it; the picture and mark come from `mallee::icons`.
struct Logo {
    image: Option<Arc<RenderImage>>,
    /// The picture for the light theme, where the logo is too pale for it.
    on_light: Option<Arc<RenderImage>>,
    mark: &'static str,
    ansi: u8,
}

fn darkened(image: &RenderImage) -> Option<Arc<RenderImage>> {
    let size = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        for channel in &mut pixel[..3] {
            *channel = 255 - *channel;
        }
    }
    let buffer = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

/// The terminal colour of an agent's mark, as the desktop draws it.
fn colour(ansi: u8) -> Rgba {
    rgb(match ansi {
        2 => 0x34b759,
        3 => 0xd4af20,
        4 => 0x4585f5,
        5 => 0xd451cf,
        6 => 0x22b8cf,
        9 => 0xff7676,
        _ => 0xb0b0b5,
    })
}

static ICONS: LazyLock<HashMap<&str, Logo>> = LazyLock::new(|| {
    let renderer = SvgRenderer::new(Arc::new(()));
    mallee::mux::AGENTS
        .iter()
        .chain(&["mallee"])
        .map(|&name| {
            let icon = mallee::icons::of(name);
            let image = icon
                .png
                .and_then(|png| Image::from_bytes(ImageFormat::Png, png.to_vec()).to_image_data(renderer.clone()).ok());
            // ponytail: the three pale logos by name; measure luminance if more arrive.
            let on_light = match name {
                "pi" | "grok" | "opencode" => image.as_deref().and_then(darkened),
                // The koala's light version keeps its cream face with a thin dark edge so it reads on white.
                "mallee" => {
                    let png = include_bytes!("../../src/icons/mallee-light.png").to_vec();
                    Image::from_bytes(ImageFormat::Png, png).to_image_data(renderer.clone()).ok()
                }
                _ => None,
            };
            (name, Logo { image, on_light, mark: icon.mark, ansi: icon.ansi })
        })
        .collect()
});

pub(crate) fn agent_icon(agent: &str, size: f32, t: &Theme) -> Div {
    let name = match agent {
        "koala" => "mallee",
        "claude-code" => "claude",
        other => other,
    };
    let slot = div()
        .flex_none()
        .size(px(size))
        .debug_selector(|| format!("icon-{name}"));
    let mark = |slot: Div, sign: &'static str, color: gpui::Hsla| {
        slot.text_center()
            .text_color(color)
            .text_size(px(size))
            .line_height(px(size))
            .child(sign)
    };
    let Some(icon) = ICONS.get(name) else {
        return mark(slot, mallee::icons::of(name).mark, t.t3);
    };
    let image = match &icon.on_light {
        Some(dark) if t.bg.l >= 0.5 => Some(dark),
        _ => icon.image.as_ref(),
    };
    match image {
        Some(image) => slot.child(img(image.clone()).size_full()),
        None => mark(slot, icon.mark, colour(icon.ansi).into()),
    }
}

pub(crate) fn state_glyph(state: State, t: &Theme) -> Option<Stateful<Div>> {
    let (sign, color, name) = match state {
        State::Working => ("●", t.tint, "Working"),
        State::Waiting => ("◆", t.wait, "Waiting"),
        State::Done => ("✓", t.t3, "Done"),
        State::Failed => ("✕", t.fail, "Failed"),
        State::Idle => return None,
    };
    Some(
        div()
            .flex_none()
            .w(px(12.))
            .text_center()
            .text_size(px(10.))
            .line_height(px(12.))
            .text_color(color)
            .id("status")
            .role(Role::Label)
            .aria_label(name)
            .child(sign),
    )
}

#[test]
fn every_agent_has_a_distinct_icon() {
    let mut seen = std::collections::HashSet::new();
    for &name in mallee::mux::AGENTS.iter().chain(["mallee"].iter()) {
        let pixels = ICONS[name].image.as_ref().unwrap().as_bytes(0).unwrap();
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
        assert!(seen.insert(pixels), "duplicate agent icon for {name}");
    }
}

#[test]
fn pale_logos_are_darkened_for_the_light_theme() {
    let luminance = |image: &RenderImage| {
        let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
        let opaque: Vec<_> = pixels.iter().filter(|p| p[3] > 128).collect();
        opaque.iter().map(|p| p[0] as u32 + p[1] as u32 + p[2] as u32).sum::<u32>() / (3 * opaque.len() as u32)
    };
    for name in ["grok", "opencode", "pi"] {
        let logo = &ICONS[name];
        let (pale, dark) = (logo.image.as_ref().unwrap(), logo.on_light.as_ref().unwrap());
        assert_eq!(pale.size(0), dark.size(0));
        assert!(luminance(pale) > 180 && luminance(dark) < 75, "{name}");
    }
    let (mallee_dark, mallee_light) = (
        ICONS["mallee"].image.as_ref().unwrap(),
        ICONS["mallee"].on_light.as_ref().unwrap(),
    );
    assert_eq!(mallee_dark.size(0), mallee_light.size(0));
    assert!(luminance(mallee_light) < luminance(mallee_dark));
    assert!(
        mallee_light
            .as_bytes(0)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 128 && (p[0] as u32 + p[1] as u32 + p[2] as u32) < 3 * 120)
    );
    assert!(ICONS.iter().filter(|(_, l)| l.on_light.is_some()).count() == 4);
}

#[test]
fn koala_strips_are_whole_frames() {
    let renderer = SvgRenderer::new(Arc::new(()));
    let strips = [
        (Strip::Idle, &include_bytes!("../icons/koala-small-idle.png")[..]),
        (Strip::Start, &include_bytes!("../icons/koala-small-think-start.png")[..]),
        (Strip::Think, &include_bytes!("../icons/koala-small-think.png")[..]),
        (Strip::End, &include_bytes!("../icons/koala-small-think-end.png")[..]),
    ];
    for (kind, png) in strips {
        let sheet = Image::from_bytes(ImageFormat::Png, png.to_vec()).to_image_data(renderer.clone()).unwrap();
        let size = sheet.size(0);
        let (w, h) = (size.width.0 as usize, size.height.0 as usize);
        assert!(w > 0 && w.is_multiple_of(FRAME_PX) && h == FRAME_PX * 2, "{kind:?}: {w}x{h}");
        let expected = w / FRAME_PX;
        let frames = KOALA.get(kind);
        assert_eq!(frames.dark.len(), expected, "{kind:?}");
        assert_eq!(frames.light.len(), expected, "{kind:?}");
        for frame in frames.dark.iter().chain(&frames.light) {
            let fsize = frame.size(0);
            assert_eq!((fsize.width.0 as usize, fsize.height.0 as usize), (FRAME_PX, FRAME_PX));
            assert!(frame.as_bytes(0).unwrap().as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        }
    }
}

#[test]
fn koala_motion_picks_the_right_strip_and_frame() {
    let counts = StripCounts { start: 3, think: 2, end: 2 };
    assert_eq!(koala_frame(Phase::Rest, counts, false, true), (Strip::Idle, 0, false));
    assert_eq!(koala_frame(Phase::Working { elapsed_ms: 0 }, counts, false, true), (Strip::Start, 0, true));
    assert_eq!(koala_frame(Phase::Working { elapsed_ms: FRAME_MS * 2 }, counts, false, true), (Strip::Start, 2, true));
    assert_eq!(koala_frame(Phase::Working { elapsed_ms: FRAME_MS * 3 }, counts, false, true), (Strip::Think, 0, true));
    assert_eq!(koala_frame(Phase::Working { elapsed_ms: FRAME_MS * 5 }, counts, false, true), (Strip::Think, 0, true));
    assert_eq!(koala_frame(Phase::Ending { elapsed_ms: 0 }, counts, false, true), (Strip::End, 0, true));
    assert_eq!(koala_frame(Phase::Ending { elapsed_ms: FRAME_MS }, counts, false, true), (Strip::End, 1, true));
    assert_eq!(koala_frame(Phase::Ending { elapsed_ms: FRAME_MS * 2 }, counts, false, true), (Strip::Idle, 0, false));
    for phase in [Phase::Rest, Phase::Working { elapsed_ms: FRAME_MS }, Phase::Ending { elapsed_ms: 0 }] {
        assert_eq!(koala_frame(phase, counts, true, true), (Strip::Idle, 0, false));
        assert_eq!(koala_frame(phase, counts, false, false), (Strip::Idle, 0, false));
    }
}

#[test]
fn aliases_share_a_logo_and_unknown_agents_keep_their_slot() {
    let mut cx = gpui::TestAppContext::single();
    let t = Theme::light();
    cx.set_global(t.clone());
    let (_, cx) = cx.add_window_view(|_, _| Icons(t));
    assert!(cx.debug_bounds("icon-claude").is_some());
    let unknown = cx.debug_bounds("icon-hermes").unwrap();
    assert_eq!(unknown.size, gpui::size(px(14.), px(14.)));
}

#[cfg(test)]
struct Icons(Theme);

#[cfg(test)]
impl Render for Icons {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .child(agent_icon("claude-code", 14., &self.0))
            .child(agent_icon("hermes", 14., &self.0))
    }
}
