use gpui::{Global, Hsla, rgb};

#[derive(Clone)]
pub struct Theme {
    pub bg: Hsla,
    pub side: Hsla,
    pub pop: Hsla,
    pub sel: Hsla,
    pub line: Hsla,
    pub line2: Hsla,
    pub t1: Hsla,
    pub t2: Hsla,
    pub t3: Hsla,
    pub hov: Hsla,
    pub tint: Hsla,
    pub tint_t: Hsla,
    pub pri: Hsla,
    pub on_pri: Hsla,
    pub tint_s: Hsla,
    pub code: Hsla,
    pub add: Hsla,
    pub del: Hsla,
    pub addt: Hsla,
    pub delt: Hsla,
    pub wait: Hsla,
    pub fail: Hsla,
}

impl Global for Theme {}

/// The font gpui names its system font on Linux, a file for each weight. Without it gpui falls back to a font of the
/// system's, always at its regular weight, and it draws a variable font (Fedora's, Ubuntu's since 24.04) regular too.
#[cfg(target_os = "linux")]
pub(crate) fn add_fonts(cx: &gpui::App) {
    macro_rules! plex {
        ($($face:literal)*) => { vec![$(include_bytes!(concat!("../fonts/IBMPlexSans-", $face, ".ttf")).as_slice().into()),*] };
    }
    if let Err(e) = cx.text_system().add_fonts(plex!("Regular" "Italic" "Medium" "SemiBold" "Bold")) {
        eprintln!("mallee-desktop: its fonts could not be read: {e:#}");
    }
}

pub(crate) fn mono(cx: &gpui::App) -> &'static str {
    let fonts = cx.text_system();
    // macOS has Menlo; the rest are common Linux system monospace fonts.
    ["SF Mono", "Menlo", "Ubuntu Sans Mono", "Ubuntu Mono", "Adwaita Mono", "Noto Sans Mono", "DejaVu Sans Mono"]
        .into_iter()
        .find(|name| {
            fonts
                .get_font_for_id(fonts.resolve_font(&gpui::font(*name)))
                .is_some_and(|f| f.family == *name)
        })
        // The packages require DejaVu, which every Linux distribution carries.
        .unwrap_or(if cfg!(target_os = "macos") { "Menlo" } else { "DejaVu Sans Mono" })
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            bg: rgb(0x111315).into(),
            side: rgb(0x15181a).into(),
            pop: rgb(0x1b1e21).into(),
            sel: rgb(0x222427).into(),
            line: rgb(0xffffff).alpha(0.075).into(),
            line2: rgb(0xffffff).alpha(0.13).into(),
            t1: rgb(0xececef).into(),
            t2: rgb(0xebebf5).alpha(0.62).into(),
            t3: rgb(0xebebf5).alpha(0.54).into(),
            hov: rgb(0xffffff).alpha(0.045).into(),
            tint: rgb(0x2ec4b0).into(),
            tint_t: rgb(0x2ec4b0).into(),
            pri: rgb(0x2ec4b0).into(),
            on_pri: rgb(0x03231f).into(),
            tint_s: rgb(0x2ec4b0).alpha(0.13).into(),
            code: rgb(0xffffff).alpha(0.035).into(),
            add: rgb(0x4cc27e).alpha(0.11).into(),
            del: rgb(0xff6b66).alpha(0.10).into(),
            addt: rgb(0x7fd9a2).into(),
            delt: rgb(0xff8f8a).into(),
            wait: rgb(0xe8a33d).into(),
            fail: rgb(0xff6b66).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            bg: rgb(0xffffff).into(),
            side: rgb(0xf6f6f7).into(),
            pop: rgb(0xffffff).into(),
            sel: rgb(0xe9e9eb).into(),
            line: rgb(0x000000).alpha(0.085).into(),
            line2: rgb(0x000000).alpha(0.14).into(),
            t1: rgb(0x1d1d1f).into(),
            t2: rgb(0x3c3c43).alpha(0.80).into(),
            t3: rgb(0x3c3c43).alpha(0.77).into(),
            hov: rgb(0x000000).alpha(0.045).into(),
            tint: rgb(0x0e9f8e).into(),
            tint_t: rgb(0x007468).into(),
            pri: rgb(0x007468).into(),
            on_pri: rgb(0xffffff).into(),
            tint_s: rgb(0x0e9f8e).alpha(0.10).into(),
            code: rgb(0x000000).alpha(0.035).into(),
            add: rgb(0x1f8f4e).alpha(0.10).into(),
            del: rgb(0xc9302c).alpha(0.09).into(),
            addt: rgb(0x1f7a45).into(),
            delt: rgb(0xb02a27).into(),
            wait: rgb(0x995400).into(),
            fail: rgb(0xc9302c).into(),
        }
    }
}
