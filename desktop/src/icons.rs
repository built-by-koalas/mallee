use crate::{Theme, catalog::State};
use gpui::{
    Div, Image, ImageFormat, RenderImage, Rgba, Role, Stateful, SvgRenderer, div, img, prelude::*,
    px, rgb,
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

struct Logo {
    image: Option<Arc<RenderImage>>,
    /// The same picture darkened, for a light-grey logo on the light theme.
    on_light: Option<Arc<RenderImage>>,
    fallback: &'static str,
    color: Rgba,
}

/// Marks an agent mallee has no logo for; never a status glyph or another agent's mark.
const UNKNOWN: &str = "◌";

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

static ICONS: LazyLock<HashMap<&str, Logo>> = LazyLock::new(|| {
    let renderer = SvgRenderer::new(Arc::new(()));
    macro_rules! png {
        ($name:literal, $mark:literal, $color:literal) => {
            png!($name, $mark, $color, false)
        };
        ($name:literal, $mark:literal, $color:literal, $pale:literal) => {{
            let bytes = include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../src/icons/",
                $name,
                ".png"
            ));
            let png = Image::from_bytes(ImageFormat::Png, bytes.to_vec());
            let image = png.to_image_data(renderer.clone()).ok();
            let on_light = image.as_deref().filter(|_| $pale).and_then(darkened);
            (
                $name,
                Logo {
                    image,
                    on_light,
                    fallback: $mark,
                    color: rgb($color),
                },
            )
        }};
    }
    HashMap::from([
        png!("claude", "✳", 0xd4af20),
        png!("codex", "◎", 0x34b759),
        png!("agy", "▲", 0x22b8cf),
        png!("pi", "π", 0x4585f5, true),
        png!("grok", "✦", 0xff7676, true),
        png!("opencode", "◧", 0xd451cf, true),
        png!("mallee", "◇", 0xb0b0b5),
    ])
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
        return mark(slot, UNKNOWN, t.t3);
    };
    let image = match &icon.on_light {
        Some(dark) if t.bg.l >= 0.5 => Some(dark),
        _ => icon.image.as_ref(),
    };
    match image {
        Some(image) => slot.child(img(image.clone()).size_full()),
        None => mark(slot, icon.fallback, icon.color.into()),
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
fn agent_fallbacks_are_unique_and_never_status_glyphs() {
    let mut seen = std::collections::HashSet::from(["●", "◆", "✓", "✕", "○", UNKNOWN]);
    for (name, icon) in ICONS.iter() {
        assert!(seen.insert(icon.fallback), "ambiguous symbol for {name}");
    }
    assert_eq!(ICONS["mallee"].fallback, "◇");
    assert_eq!(ICONS["agy"].fallback, "▲");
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
    assert!(ICONS.iter().filter(|(_, l)| l.on_light.is_some()).count() == 3);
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
