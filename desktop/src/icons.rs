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
    fallback: &'static str,
    color: Rgba,
}

static ICONS: LazyLock<HashMap<&str, Logo>> = LazyLock::new(|| {
    let renderer = SvgRenderer::new(Arc::new(()));
    macro_rules! png {
        ($name:literal, $mark:literal, $color:literal) => {{
            let bytes = include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../src/icons/",
                $name,
                ".png"
            ));
            let png = Image::from_bytes(ImageFormat::Png, bytes.to_vec());
            let image = png.to_image_data(renderer.clone()).ok();
            (
                $name,
                Logo {
                    image,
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
        png!("pi", "π", 0x4585f5),
        png!("grok", "✦", 0xff7676),
        png!("opencode", "◧", 0xd451cf),
        png!("mallee", "◇", 0xb0b0b5),
    ])
});

pub(crate) fn agent_icon(agent: &str, size: f32) -> Div {
    let name = if agent == "koala" { "mallee" } else { agent };
    div().when_some(ICONS.get(name), |d, icon| {
        let slot = d
            .flex_none()
            .size(px(size))
            .debug_selector(|| format!("icon-{name}"));
        match &icon.image {
            Some(image) => slot.child(img(image.clone()).size_full()),
            None => slot
                .text_center()
                .text_color(icon.color)
                .text_size(px(size))
                .line_height(px(size))
                .child(icon.fallback),
        }
    })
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
    let mut seen = std::collections::HashSet::from(["●", "◆", "✓", "✕", "○"]);
    for (name, icon) in ICONS.iter() {
        assert!(seen.insert(icon.fallback), "ambiguous symbol for {name}");
    }
    assert_eq!(ICONS["mallee"].fallback, "◇");
    assert_eq!(ICONS["agy"].fallback, "▲");
}
