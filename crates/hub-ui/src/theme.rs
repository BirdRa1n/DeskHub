//! Color tokens of the window, see `docs/design/README.md`.

use gpui::{Hsla, WindowAppearance, rgb};
use hub_core::{Design, Palette};

use crate::motion::blend;

#[derive(Clone, Copy)]
pub struct Tokens<C> {
    pub design: Design,
    pub background: C,
    pub sidebar: C,
    pub surface: C,
    pub fill: C,
    pub border: C,
    pub text: C,
    pub text_muted: C,
    pub accent: C,
    pub on_accent: C,
    /// Levels, charts and icons. Not the accent where that is close to `warning_strong`, or a full
    /// battery would look like a low one.
    pub quiet_accent: C,
    pub warning: C,
    pub warning_subtle: C,
    pub on_warning: C,
    pub warning_strong: C,
    pub warning_fill: C,
    pub charging: C,
    pub device_body: C,
    /// Under devices with lights, dark in every palette so that their colors stand out.
    pub map: C,
    pub on_map: C,
}

/// As they are written down, `0xRRGGBB`.
type Colors = Tokens<u32>;
/// As they are drawn.
pub type Theme = Tokens<Hsla>;

impl<C> Tokens<C> {
    fn zip<D>(self, other: Self, both: impl Fn(C, C) -> D) -> Tokens<D> {
        Tokens {
            design: self.design,
            background: both(self.background, other.background),
            sidebar: both(self.sidebar, other.sidebar),
            surface: both(self.surface, other.surface),
            fill: both(self.fill, other.fill),
            border: both(self.border, other.border),
            text: both(self.text, other.text),
            text_muted: both(self.text_muted, other.text_muted),
            accent: both(self.accent, other.accent),
            on_accent: both(self.on_accent, other.on_accent),
            quiet_accent: both(self.quiet_accent, other.quiet_accent),
            warning: both(self.warning, other.warning),
            warning_subtle: both(self.warning_subtle, other.warning_subtle),
            on_warning: both(self.on_warning, other.on_warning),
            warning_strong: both(self.warning_strong, other.warning_strong),
            warning_fill: both(self.warning_fill, other.warning_fill),
            charging: both(self.charging, other.charging),
            device_body: both(self.device_body, other.device_body),
            map: both(self.map, other.map),
            on_map: both(self.on_map, other.on_map),
        }
    }
}

impl Theme {
    pub fn new(palette: Palette, design: Design, appearance: WindowAppearance) -> Self {
        let dark = matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark);
        let c = Colors::new(palette, design, dark);
        c.zip(c, |c, _| rgb(c).into())
    }

    /// The colors on the way to other ones, from 0 to 1. The design stays.
    pub fn mix(self, to: Self, share: f32) -> Self {
        Self { design: self.design, ..self.zip(to, |from, to| blend(from, to, share)) }
    }

    pub fn is_stage(self) -> bool {
        self.design == Design::Stage
    }

    /// For what is drawn on `map`.
    pub fn unlit(self) -> Self {
        let faint = self.on_map.opacity(0.2);
        let (text, device_body) = match self.design {
            Design::Panel => (rgb(0xF4F5F6).into(), rgb(0x111214).into()),
            Design::Stage => (self.on_map, self.map),
        };
        Self {
            background: self.map,
            surface: self.map,
            fill: faint,
            border: faint,
            text,
            text_muted: self.on_map,
            accent: text,
            on_accent: self.map,
            quiet_accent: text,
            device_body,
            ..self
        }
    }
}

/// The two colors that stand for a palette where it is chosen.
pub fn swatch(palette: Palette) -> [Hsla; 2] {
    let colors = match palette {
        Palette::Graphite => [0x2B2E33, 0xFF8A78],
        Palette::Cobalt => [0x2F4BE0, 0xFFB98F],
        Palette::Plum => [0x812663, 0xFFB394],
        Palette::Moss => [0x46641A, 0xC5B2FF],
    };
    colors.map(|c| rgb(c).into())
}

impl Colors {
    fn new(palette: Palette, design: Design, dark: bool) -> Self {
        match design {
            Design::Panel => Self::panel(palette, dark),
            Design::Stage => Self::stage(palette, dark),
        }
    }

    /// One color fills the window, a second one draws everything on it.
    fn stage(palette: Palette, dark: bool) -> Self {
        let [ground, ink, soft, fill, on_ink, device_body, map, on_map] = match (palette, dark) {
            (Palette::Graphite, false) => {
                [0xFF8A78, 0x2A0A05, 0x55190F, 0xF87562, 0xFF9F8F, 0xFFA798, 0x2A0A05, 0xFF8A78]
            }
            (Palette::Graphite, true) => {
                [0x1B1516, 0xFF9C8C, 0xFF9C8C, 0x3A2523, 0x1B1516, 0x2C2020, 0x2C2020, 0xFF9C8C]
            }
            (Palette::Cobalt, false) => {
                [0x2F4BE0, 0xFFFFFF, 0xE3E8FF, 0x4C65EA, 0x1A2A8C, 0x5870EE, 0x141F6E, 0xC9D3FF]
            }
            (Palette::Cobalt, true) => {
                [0x0F1738, 0xAFBEFF, 0xAFBEFF, 0x1D2857, 0x0F1738, 0x1A2450, 0x1A2450, 0xAFBEFF]
            }
            (Palette::Plum, false) => {
                [0xFFB394, 0x3A1230, 0x5C2A48, 0xF99C78, 0xFFB394, 0xFFC9B2, 0x3A1230, 0xFFB394]
            }
            (Palette::Plum, true) => {
                [0x2A0F26, 0xFFB394, 0xFFB394, 0x451D3C, 0x2A0F26, 0x3B1934, 0x3B1934, 0xFFB394]
            }
            (Palette::Moss, false) => {
                [0xC5B2FF, 0x22183F, 0x453672, 0xB29BF7, 0xC5B2FF, 0xD8CAFF, 0x22183F, 0xC5B2FF]
            }
            (Palette::Moss, true) => {
                [0x1B1432, 0xC5B2FF, 0xC5B2FF, 0x32265A, 0x1B1432, 0x281E49, 0x281E49, 0xC5B2FF]
            }
        };
        Self {
            design: Design::Stage,
            background: ground,
            sidebar: ground,
            surface: ground,
            fill,
            border: fill,
            text: ink,
            text_muted: soft,
            accent: ink,
            on_accent: on_ink,
            quiet_accent: ink,
            // What needs the user is told by an inverted notice.
            warning: ink,
            warning_subtle: ink,
            on_warning: on_ink,
            warning_strong: on_ink,
            warning_fill: fill,
            charging: ink,
            device_body,
            map,
            on_map,
        }
    }

    fn panel(palette: Palette, dark: bool) -> Self {
        match (palette, dark) {
            (Palette::Graphite, false) => Self {
                design: Design::Panel,
                background: 0xEBECED,
                sidebar: 0xF9F9FA,
                surface: 0xFFFFFF,
                fill: 0xDEE0E3,
                border: 0xE1E3E5,
                text: 0x191B1E,
                text_muted: 0x55595F,
                // The orange of the app icon, as dark as white text on it needs.
                accent: 0xD73F11,
                on_accent: 0xFFFFFF,
                quiet_accent: 0x2B2E33,
                warning: 0xB5301C,
                warning_subtle: 0xFFD5CD,
                on_warning: 0x4D130A,
                warning_strong: 0xE5432B,
                warning_fill: 0xF6AB9E,
                charging: 0xE5A100,
                device_body: 0xEDEEF0,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Graphite, true) => Self {
                design: Design::Panel,
                background: 0x17181A,
                sidebar: 0x1F2123,
                surface: 0x26282B,
                fill: 0x3E4246,
                border: 0x383B3F,
                text: 0xF4F5F6,
                text_muted: 0xAEB3B9,
                accent: 0xFF8974,
                on_accent: 0x2A0A05,
                quiet_accent: 0xECEEF0,
                warning: 0xFF9C8A,
                warning_subtle: 0x532119,
                on_warning: 0xFFE1DB,
                warning_strong: 0xFF7460,
                warning_fill: 0x7B3A30,
                charging: 0xFFCB52,
                device_body: 0x34373B,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Cobalt, false) => Self {
                design: Design::Panel,
                background: 0xE6EAF7,
                sidebar: 0xF8F9FE,
                surface: 0xFFFFFF,
                fill: 0xDDE2F0,
                border: 0xDFE4F2,
                text: 0x111A3A,
                text_muted: 0x505A7C,
                accent: 0x2440D8,
                on_accent: 0xFFFFFF,
                quiet_accent: 0x2440D8,
                warning: 0xB23A00,
                warning_subtle: 0xFFDFC9,
                on_warning: 0x4A1B00,
                warning_strong: 0xD9480F,
                warning_fill: 0xF5BF9F,
                charging: 0xEFA400,
                device_body: 0xE8ECF8,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Cobalt, true) => Self {
                design: Design::Panel,
                background: 0x10152B,
                sidebar: 0x181E3A,
                surface: 0x1C2344,
                fill: 0x313A66,
                border: 0x2B3460,
                text: 0xEEF1FF,
                text_muted: 0xA9B2D6,
                accent: 0x7E95FF,
                on_accent: 0x0A1030,
                quiet_accent: 0x7E95FF,
                warning: 0xFFA976,
                warning_subtle: 0x4A2614,
                on_warning: 0xFFE3D1,
                warning_strong: 0xFF8A47,
                warning_fill: 0x6E3D22,
                charging: 0xFFC54A,
                device_body: 0x262F58,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Plum, false) => Self {
                design: Design::Panel,
                background: 0xF1E8F0,
                sidebar: 0xFCF8FB,
                surface: 0xFFFFFF,
                fill: 0xE8DCE6,
                border: 0xEADFE8,
                text: 0x32142F,
                text_muted: 0x6B4E67,
                accent: 0x812663,
                on_accent: 0xFFFFFF,
                quiet_accent: 0x812663,
                warning: 0xA83A00,
                warning_subtle: 0xFFD9C4,
                on_warning: 0x4A1B00,
                warning_strong: 0xD9541E,
                warning_fill: 0xF3B797,
                charging: 0xE3A008,
                device_body: 0xF4EBF3,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Plum, true) => Self {
                design: Design::Panel,
                background: 0x22101F,
                sidebar: 0x2D182A,
                surface: 0x351D31,
                fill: 0x54354E,
                border: 0x4D2F48,
                text: 0xFBEFF8,
                text_muted: 0xCBAEC5,
                accent: 0xF0A5D3,
                on_accent: 0x3A0B2B,
                quiet_accent: 0xF0A5D3,
                warning: 0xFFB08A,
                warning_subtle: 0x54281A,
                on_warning: 0xFFE4D8,
                warning_strong: 0xFF8D5C,
                warning_fill: 0x7A4430,
                charging: 0xFFCB5C,
                device_body: 0x45283F,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Moss, false) => Self {
                design: Design::Panel,
                background: 0xEBEEE2,
                sidebar: 0xFAFBF6,
                surface: 0xFFFFFF,
                fill: 0xDEE3D1,
                border: 0xE0E5D3,
                text: 0x1E2912,
                text_muted: 0x555F47,
                accent: 0x46641A,
                on_accent: 0xFFFFFF,
                quiet_accent: 0x46641A,
                warning: 0xA33B00,
                warning_subtle: 0xE6DBFF,
                on_warning: 0x2B1A5C,
                warning_strong: 0x6A45D1,
                warning_fill: 0xC8B5F5,
                charging: 0xD9A400,
                device_body: 0xEEF1E6,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
            (Palette::Moss, true) => Self {
                design: Design::Panel,
                background: 0x171C10,
                sidebar: 0x1F2616,
                surface: 0x262E1B,
                fill: 0x3E4A2F,
                border: 0x3A452B,
                text: 0xF2F6E9,
                text_muted: 0xB4BFA3,
                accent: 0xB9DB7E,
                on_accent: 0x1B2A05,
                quiet_accent: 0xB9DB7E,
                warning: 0xFFB27A,
                warning_subtle: 0x33285A,
                on_warning: 0xEBE3FF,
                warning_strong: 0xB49BFF,
                warning_fill: 0x55458C,
                charging: 0xFFD056,
                device_body: 0x333D25,
                map: 0x25272A,
                on_map: 0x9BA1A8,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast of two colors.
    fn contrast(a: u32, b: u32) -> f64 {
        let light = |color: u32| {
            let part = |shift: u32| {
                let c = f64::from((color >> shift) & 0xFF) / 255.;
                if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_palette_is_readable_in_light_and_dark() {
        let looks = Palette::ALL.into_iter().flat_map(|p| [(p, false), (p, true)]);
        let looks = looks.flat_map(|(p, d)| [(p, Design::Panel, d), (p, Design::Stage, d)]);
        for (palette, design, dark) in looks {
            let c = Colors::new(palette, design, dark);
            let grounds = [c.background, c.sidebar, c.surface, c.fill];
            let on_grounds = |text| grounds.map(|ground| (text, ground));
            let mut texts = vec![on_grounds(c.text), on_grounds(c.warning)];
            match design {
                Design::Panel => texts.push(on_grounds(c.text_muted)),
                // There it is only on the background.
                Design::Stage => texts.push([(c.text_muted, c.background); 4]),
            }
            let more =
                [(c.on_accent, c.accent), (c.on_warning, c.warning_subtle), (c.on_map, c.map)];
            for (text, ground) in texts.into_iter().flatten().chain(more) {
                let found = contrast(text, ground);
                assert!(
                    found >= 4.5,
                    "{palette:?}, {design:?}, dark {dark}: {text:06X} on {ground:06X}: {found:.2}"
                );
            }
            // Bars, switches and the line of a chart.
            for ground in [c.background, c.surface, c.fill] {
                for color in [c.accent, c.quiet_accent] {
                    let found = contrast(color, ground);
                    assert!(
                        found >= 3.,
                        "{palette:?}, {design:?}, dark {dark}: {color:06X} on {ground:06X}: {found:.2}"
                    );
                }
            }
        }
    }
}
