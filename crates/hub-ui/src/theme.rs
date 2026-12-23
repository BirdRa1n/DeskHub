//! Tokens of the Calm design, see `docs/design/README.md`.

use gpui::{Hsla, WindowAppearance, rgb};

#[derive(Clone, Copy)]
pub struct Theme {
    pub background: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub accent_subtle: Hsla,
    pub warning: Hsla,
    pub warning_subtle: Hsla,
    pub device_body: Hsla,
}

impl Theme {
    pub fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark);
        let pick = |on_light, on_dark| rgb(if dark { on_dark } else { on_light }).into();
        Self {
            background: pick(0xF4F5F5, 0x1D2021),
            surface: pick(0xFFFFFF, 0x282C2D),
            surface_hover: pick(0xE9EBEB, 0x303536),
            border: pick(0xDFE2E2, 0x3A4041),
            text: pick(0x1B1E1F, 0xF1F3F3),
            text_muted: pick(0x5A6264, 0xAAB2B4),
            accent: pick(0x0B6B62, 0x5FC9BB),
            on_accent: pick(0xFFFFFF, 0x06231F),
            accent_subtle: pick(0xD9EBE8, 0x23433F),
            warning: pick(0xA13B00, 0xFFB27D),
            warning_subtle: pick(0xFDEADB, 0x46301F),
            device_body: pick(0xECEEEE, 0x363B3C),
        }
    }
}
