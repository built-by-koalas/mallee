use crate::{Theme, catalog::State};
use gpui::{
    Animation, AnimationExt, Div, Image, ImageFormat, RenderImage, Rgba, Role, Stateful,
    SvgRenderer, div, img, prelude::*, px, rgb,
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::Duration,
};

const FRAME_PX: usize = 128;
const FRAME_MS: u64 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Strip {
    Idle,
    Think,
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
    think: StripFrames,
}

impl KoalaStrips {
    fn get(&self, strip: Strip) -> &StripFrames {
        match strip {
            Strip::Idle => &self.idle,
            Strip::Think => &self.think,
        }
    }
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
        think: cut_strip(include_bytes!("../icons/koala-small-think.png"), &renderer),
    }
});

/// Which strip and frame to show for koala's sidebar row, and whether an animation should run.
pub(crate) fn koala_frame(
    working: bool,
    think_frames: usize,
    elapsed_ms: u64,
    reduce_motion: bool,
    on_screen: bool,
) -> (Strip, usize, bool) {
    if reduce_motion || !on_screen || !working || think_frames == 0 {
        return (Strip::Idle, 0, false);
    }
    let step = (elapsed_ms / FRAME_MS) as usize % think_frames;
    (Strip::Think, step, true)
}

/// First frame of the small idle koala, still (sign-in).
pub(crate) fn koala_still(size: f32, t: &Theme) -> Div {
    let slot = div().flex_none().size(px(size)).debug_selector(|| "icon-mallee".into());
    match KOALA.idle.for_light(t.bg.l >= 0.5).first() {
        Some(image) => slot.child(img(image.clone()).size_full()),
        None => agent_icon("koala", size, t),
    }
}

fn koala_animated(id: &'static str, strip: Strip, size: f32, t: &Theme) -> Div {
    let light = t.bg.l >= 0.5;
    let frames = KOALA.get(strip).for_light(light);
    if frames.len() <= 1 {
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
                id,
                Animation::new(duration).repeat_synced().with_steps(count),
                move |d, phase| {
                    let i = ((phase * count as f32) as usize).min(count - 1);
                    match KOALA.get(strip).for_light(light).get(i) {
                        Some(image) => d.child(img(image.clone()).size_full()),
                        None => d,
                    }
                },
            ),
        )
}

/// Small koala on its idle strip (first page), still when reduced motion is on.
pub(crate) fn koala_idle(size: f32, t: &Theme, reduce_motion: bool) -> Div {
    if reduce_motion {
        koala_still(size, t)
    } else {
        koala_animated("koala-idle", Strip::Idle, size, t)
    }
}

/// Koala's sidebar row: think while koala itself works on screen; still otherwise, with no timer.
pub(crate) fn koala_row(size: f32, working: bool, on_screen: bool, reduce_motion: bool, t: &Theme) -> Div {
    let count = KOALA.think.for_light(t.bg.l >= 0.5).len();
    if koala_frame(working, count, 0, reduce_motion, on_screen).2 {
        koala_animated("koala-think", Strip::Think, size, t)
    } else {
        koala_still(size, t)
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
        (Strip::Think, &include_bytes!("../icons/koala-small-think.png")[..]),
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
    assert_eq!(koala_frame(false, 4, 0, false, true), (Strip::Idle, 0, false));
    assert_eq!(koala_frame(true, 4, 0, false, true), (Strip::Think, 0, true));
    assert_eq!(koala_frame(true, 4, FRAME_MS * 3, false, true), (Strip::Think, 3, true));
    assert_eq!(koala_frame(true, 4, FRAME_MS * 5, false, true), (Strip::Think, 1, true));
    assert_eq!(koala_frame(true, 0, FRAME_MS, false, true), (Strip::Idle, 0, false));
    assert_eq!(koala_frame(true, 4, FRAME_MS, true, true), (Strip::Idle, 0, false));
    assert_eq!(koala_frame(true, 4, FRAME_MS, false, false), (Strip::Idle, 0, false));
    assert_eq!(koala_frame(false, 4, FRAME_MS, true, true), (Strip::Idle, 0, false));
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