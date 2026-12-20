use crate::{Theme, catalog::State};
use gpui::{
    Div, Image, ImageFormat, RenderImage, Role, Stateful, SvgRenderer, div, img, prelude::*, px,
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

static ICONS: LazyLock<HashMap<&str, Arc<RenderImage>>> = LazyLock::new(|| {
    macro_rules! png {
        ($name:literal) => {
            (
                $name,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../src/icons/",
                    $name,
                    ".png"
                ))
                .as_slice(),
            )
        };
    }
    let renderer = SvgRenderer::new(Arc::new(()));
    [
        png!("claude"),
        png!("codex"),
        png!("agy"),
        png!("pi"),
        png!("grok"),
        png!("opencode"),
        png!("mallee"),
    ]
    .into_iter()
    .map(|(name, bytes)| {
        let png = Image::from_bytes(ImageFormat::Png, bytes.to_vec());
        (
            name,
            png.to_image_data(renderer.clone())
                .expect("embedded agent icon"),
        )
    })
    .collect()
});

pub(crate) fn agent_icon(agent: &str, size: f32) -> Div {
    let name = if agent == "koala" { "mallee" } else { agent };
    div().when_some(ICONS.get(name), |d, icon| {
        d.flex_none()
            .size(px(size))
            .debug_selector(|| format!("icon-{name}"))
            .child(img(icon.clone()).size_full())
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
        let pixels = ICONS[name].as_bytes(0).unwrap();
        assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] != 0));
        assert!(seen.insert(pixels), "duplicate agent icon for {name}");
    }
}
