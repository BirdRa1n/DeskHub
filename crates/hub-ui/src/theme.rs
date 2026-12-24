//! Color tokens of the window, see `docs/design/README.md`.

use gpui::{Background, Hsla, WindowAppearance, linear_color_stop, linear_gradient, rgb};
use hub_core::{Design, Ground, Mode, Palette, Settings};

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

/// Every choice that the colors depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paint {
    pub palette: Palette,
    pub ground: Ground,
    /// 0 where the palette does not use it, so that a change of it changes nothing.
    pub accent: u32,
    pub dark: bool,
}

impl Paint {
    pub fn new(settings: &Settings, appearance: WindowAppearance) -> Self {
        let night = matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark);
        let palette = settings.palette;
        Self {
            palette,
            ground: settings.ground,
            accent: if palette == Palette::Custom { settings.accent } else { 0 },
            dark: match settings.mode {
                Mode::System => night,
                Mode::Light => false,
                Mode::Dark => true,
            },
        }
    }
}

impl Theme {
    pub fn new(paint: Paint, design: Design) -> Self {
        let c = Colors::new(paint, design);
        c.zip(c, |c, _| rgb(c).into())
    }

    /// The colors on the way to other ones, from 0 to 1. The design stays.
    pub fn mix(self, to: Self, share: f32) -> Self {
        Self { design: self.design, ..self.zip(to, |from, to| blend(from, to, share)) }
    }

    /// The accent with some depth, for what is filled with it. It gets no closer to its text.
    pub fn vivid(self) -> Background {
        let away = if self.on_accent.l > 0.5 { gpui::black() } else { gpui::white() };
        let deep = blend(self.accent, away, 0.2);
        linear_gradient(135., linear_color_stop(self.accent, 0.), linear_color_stop(deep, 1.))
    }

    /// Behind the whole window.
    pub fn backdrop(self) -> Background {
        if self.is_stage() {
            return self.background.into();
        }
        let glow = blend(self.background, self.accent, 0.05);
        linear_gradient(200., linear_color_stop(glow, 0.), linear_color_stop(self.background, 0.55))
    }

    /// Under a picture in the Stage, a little apart from the background.
    pub fn spotlight(self) -> Background {
        let near = blend(self.background, self.text, 0.045);
        let glow = blend(near, self.accent, 0.1);
        linear_gradient(160., linear_color_stop(glow, 0.), linear_color_stop(near, 0.7))
    }

    /// The color of all icons: the hue of the accent, so that they do not look like the text. As
    /// light or dark as it has to be on the grounds of the palette.
    pub fn tint(self) -> Hsla {
        let accent = self.accent;
        let (hue, strong) = if accent.s < 0.12 { (0.6, 0.6) } else { (accent.h, accent.s) };
        let dark = self.background.l < 0.5;
        let mut tint =
            Hsla { h: hue, s: strong.clamp(0.5, 0.85), l: if dark { 0.68 } else { 0.46 }, a: 1. };
        let seen = |tint| {
            let grounds = [self.background, self.sidebar, self.surface, self.tinted(tint)];
            grounds.iter().all(|ground| contrast(written(tint), written(*ground)) >= 3.)
        };
        while !seen(tint) && (0.05..0.95).contains(&tint.l) {
            tint.l += if dark { 0.03 } else { -0.03 };
        }
        tint
    }

    /// The ground of an icon with this color.
    pub fn tinted(self, tint: Hsla) -> Hsla {
        blend(self.surface, tint, 0.16)
    }

    pub fn is_stage(self) -> bool {
        self.design == Design::Stage
    }

    /// For what is drawn on `map`.
    pub fn unlit(self) -> Self {
        let faint = self.on_map.opacity(0.2);
        let (text, device_body) = (rgb(0xF4F5F6).into(), rgb(0x3A3E45).into());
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

fn parts(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 0xFF) as f32)
}

fn written(color: Hsla) -> u32 {
    let color = gpui::Rgba::from(color);
    [color.r, color.g, color.b]
        .iter()
        .fold(0, |sum, part| sum << 8 | (part * 255.).round().clamp(0., 255.) as u32)
}

fn mix(from: u32, to: u32, share: f32) -> u32 {
    let (from, to) = (parts(from), parts(to));
    (0..3).fold(0, |color, i| {
        color << 8 | (from[i] + (to[i] - from[i]) * share).round().clamp(0., 255.) as u32
    })
}

/// WCAG contrast of two colors.
fn contrast(a: u32, b: u32) -> f32 {
    let light = |color| {
        let [r, g, b] = parts(color).map(|c| {
            let c = c / 255.;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// `color`, as far on its way to `toward` as it needs to be read on all of `grounds`.
fn readable(color: u32, grounds: &[u32], least: f32, toward: u32) -> u32 {
    let steps = (0..=25).map(|step| mix(color, toward, step as f32 / 25.));
    let enough = |c: &u32| grounds.iter().all(|ground| contrast(*c, *ground) >= least);
    steps.clone().find(enough).unwrap_or(toward)
}

/// Near black or white, whichever reads better.
fn ink_on(ground: u32) -> u32 {
    let best = |a, b| if contrast(a, ground) >= contrast(b, ground) { a } else { b };
    let ink = best(0x0B0D12, 0xFFFFFF);
    if contrast(ink, ground) >= 4.5 { ink } else { best(0x000000, 0xFFFFFF) }
}

/// Close to the red of a warning.
fn is_reddish(color: u32) -> bool {
    let [r, g, b] = parts(color);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    r == max && max - min > 40. && (g - b).abs() / (max - min) < 0.5
}

/// The few colors that a palette is made from. The others follow, see `Colors::made`.
#[derive(Clone, Copy)]
struct Base {
    background: u32,
    surface: u32,
    border: u32,
    text: u32,
    muted: u32,
    accent: u32,
}

impl Base {
    fn of([background, surface, border, text, muted, accent]: [u32; 6]) -> Self {
        Self { background, surface, border, text, muted, accent }
    }

    /// The palettes with both forms made by hand.
    fn pair(palette: Palette, dark: bool) -> Option<Self> {
        let [light, night] = match palette {
            Palette::Sakura => [
                [0xFBF0F3, 0xFFFFFF, 0xF2DBE2, 0x3A1F2B, 0x80606D, 0xC23A6B],
                [0x1C1418, 0x271C21, 0x3D2C34, 0xF9ECF1, 0xBFA3AF, 0xF7A8C0],
            ],
            Palette::Ocean => [
                [0xEDF6F7, 0xFFFFFF, 0xD3E6E8, 0x0F2A30, 0x4F6A70, 0x0B7F8C],
                [0x0A1A20, 0x11252D, 0x1E3A45, 0xE3F3F5, 0x8FB0B8, 0x2FC4CF],
            ],
            Palette::Mint => [
                [0xEFF8F4, 0xFFFFFF, 0xD5EAE1, 0x12302A, 0x4F6E64, 0x128A68],
                [0x0F1917, 0x172421, 0x263A35, 0xE6F5F0, 0x93AFA6, 0x5FE0B5],
            ],
            Palette::Sunset => [
                [0xFDF3EC, 0xFFFFFF, 0xF3DFD2, 0x33201A, 0x7A6055, 0xBF4A12],
                [0x1D1320, 0x291B2D, 0x402B45, 0xFAEDEA, 0xBCA0B4, 0xFF9A5A],
            ],
            Palette::Cherry => [
                [0xFAF1F1, 0xFFFFFF, 0xEEDADB, 0x2F1518, 0x7A5C5F, 0xB3213B],
                [0x191113, 0x251A1D, 0x3C2A2E, 0xF8EBED, 0xBBA0A5, 0xF0667C],
            ],
            Palette::Tokyo => [
                [0xECEDF5, 0xFFFFFF, 0xD5D8E8, 0x1F2335, 0x565B78, 0x3559C7],
                [0x1A1B26, 0x24283B, 0x363B54, 0xD5DBF5, 0x9AA5CE, 0x7AA2F7],
            ],
            Palette::Solarized => [
                [0xFDF6E3, 0xFFFBF0, 0xE6DDC4, 0x073642, 0x586E75, 0x876500],
                [0x002B36, 0x073642, 0x1A4A57, 0xEEE8D5, 0x93A1A1, 0xD0A215],
            ],
            Palette::Neon => [
                [0xF5F7F2, 0xFFFFFF, 0xDFE5D8, 0x161B12, 0x596153, 0x4F7D00],
                [0x0A0B0A, 0x141614, 0x2A2E2A, 0xF2F7F0, 0xA0A89E, 0xB6FF3B],
            ],
            _ => return None,
        };
        Some(Self::of(if dark { night } else { light }))
    }

    /// The accent, and the form that was made by hand: whether that is dark, and its colors.
    fn written(palette: Palette) -> Option<(bool, Self)> {
        let (dark, colors) = match palette {
            Palette::Amber => (true, [0x0C1426, 0x142038, 0x223052, 0xE8ECF5, 0x8D97AD, 0xF2A516]),
            Palette::Forest => (true, [0x101613, 0x17201B, 0x26342B, 0xE7F0E9, 0x93A898, 0x2F9E41]),
            Palette::Electric => {
                (true, [0x0C1426, 0x142038, 0x223052, 0xE8ECF5, 0x8D97AD, 0x1EAAFF])
            }
            Palette::Sky => (false, [0xF4F6FB, 0xFFFFFF, 0xE8EAED, 0x202124, 0x5F6368, 0x1A73E8]),
            Palette::Lavender => {
                (false, [0xF7F6FB, 0xFFFFFF, 0xE6E3F0, 0x1E1B2E, 0x6E6987, 0x6E5BD6])
            }
            Palette::Coral => (false, [0xFBF7F5, 0xFFFFFF, 0xEFE5E0, 0x2A1D19, 0x84716A, 0xCF553F]),
            Palette::Sepia => (false, [0xF6F1E8, 0xFCF9F3, 0xE5DCCB, 0x2E2618, 0x7D6F57, 0x8F6127]),
            Palette::Dracula => {
                (true, [0x1E1F29, 0x282A36, 0x383A4A, 0xF8F8F2, 0xA3A6BF, 0xBD93F9])
            }
            Palette::Nord => (true, [0x2E3440, 0x363D4B, 0x4C566A, 0xECEFF4, 0xAEB7C6, 0x88C0D0]),
            Palette::Synthwave => {
                (true, [0x140F1F, 0x1D162C, 0x2E2443, 0xF4EEFF, 0xA99BC4, 0xE45BB1])
            }
            Palette::Coffee => (true, [0x15110E, 0x1F1915, 0x322921, 0xF2EAE2, 0xA8988A, 0xC08A5B]),
            _ => return None,
        };
        Some((dark, Self::of(colors)))
    }

    /// The other form of a palette, or one from an accent alone.
    fn derived(accent: u32, dark: bool) -> Self {
        Self::of(match dark {
            false => [
                mix(0xF3F4F7, accent, 0.07),
                0xFFFFFF,
                mix(0xE3E6EB, accent, 0.12),
                0x161A22,
                0x555C6B,
                accent,
            ],
            true => [
                mix(0x0E1117, accent, 0.06),
                mix(0x161A22, accent, 0.07),
                mix(0x272C37, accent, 0.14),
                0xE9ECF2,
                0x9AA3B2,
                accent,
            ],
        })
    }

    /// Another ground for any palette. `None` for its own.
    fn on(ground: Ground, accent: u32, dark: bool) -> Option<Self> {
        let [background, surface, border, text, muted] = match (ground, dark) {
            (Ground::Palette, _) => return None,
            (Ground::Neutral, false) => [0xF4F4F5, 0xFFFFFF, 0xE4E4E7, 0x18181B, 0x5F5F68],
            (Ground::Neutral, true) => [0x0F0F11, 0x18181B, 0x2A2A2E, 0xF4F4F5, 0xA1A1AA],
            (Ground::Warm, false) => [0xF5F1EA, 0xFFFCF7, 0xE5DDD0, 0x231D16, 0x6D6358],
            (Ground::Warm, true) => [0x16120E, 0x201B16, 0x342B22, 0xF3ECE3, 0xA89A8B],
            (Ground::Cool, false) => [0xEEF2F8, 0xFFFFFF, 0xDBE3EE, 0x0F1A2B, 0x556274],
            (Ground::Cool, true) => [0x0B1220, 0x121B2E, 0x22304A, 0xE6ECF6, 0x8F9BB3],
            (Ground::Tinted, false) => [
                mix(0xF4F4F5, accent, 0.1),
                mix(0xFFFFFF, accent, 0.03),
                mix(0xE4E4E7, accent, 0.22),
                0x18181B,
                0x55555E,
            ],
            (Ground::Tinted, true) => [
                mix(0x0F0F11, accent, 0.12),
                mix(0x18181B, accent, 0.1),
                mix(0x2A2A2E, accent, 0.24),
                0xF4F4F5,
                0xA7A7B0,
            ],
            (Ground::Contrast, false) => [0xFFFFFF, 0xFFFFFF, 0xC4C4CC, 0x000000, 0x3F3F46],
            (Ground::Contrast, true) => [0x000000, 0x0A0A0B, 0x3A3A40, 0xFFFFFF, 0xC4C4CC],
        };
        Some(Self::of([background, surface, border, text, muted, accent]))
    }
}

impl Colors {
    fn new(paint: Paint, design: Design) -> Self {
        let Paint { palette, ground, accent, dark } = paint;
        let pair = Base::pair(palette, dark).map(|base| (dark, base));
        let written = pair.or_else(|| Base::written(palette));
        let (base, by_hand) = match (palette, written) {
            (_, Some((form, base))) if form == dark => (base, None),
            (_, Some((_, base))) => (Base::derived(base.accent, dark), None),
            (Palette::Custom, _) => (Base::derived(accent, dark), None),
            _ => {
                let colors = Self::panel(palette, dark);
                (Base::derived(colors.accent, dark), Some(colors))
            }
        };
        let colors = match (Base::on(ground, base.accent, dark), by_hand) {
            (Some(base), _) => Self::made(base, dark),
            (None, Some(colors)) => colors,
            (None, None) => Self::made(base, dark),
        };
        if design == Design::Stage { colors.staged() } else { colors }
    }

    /// What means something, such as a warning, is the same in all of them.
    fn made(base: Base, dark: bool) -> Self {
        let Base { background, surface, border, text, muted, accent } = base;
        let same = Self::panel(Palette::Graphite, dark);
        let sidebar = if dark { mix(background, surface, 0.6) } else { mix(surface, accent, 0.02) };
        let fill = mix(mix(surface, text, if dark { 0.13 } else { 0.1 }), accent, 0.05);
        let grounds = [background, sidebar, surface, fill];
        let accent = readable(accent, &grounds, 3., if dark { 0xFFFFFF } else { 0x000000 });
        Self {
            background,
            sidebar,
            surface,
            fill,
            border,
            text,
            text_muted: readable(muted, &grounds, 4.5, text),
            accent,
            on_accent: ink_on(accent),
            quiet_accent: if is_reddish(accent) { text } else { accent },
            warning: readable(same.warning, &grounds, 4.5, text),
            device_body: mix(surface, text, if dark { 0.1 } else { 0.07 }),
            ..same
        }
    }

    /// The Stage has no cards: everything is on the background.
    fn staged(self) -> Self {
        Self { design: Design::Stage, sidebar: self.background, surface: self.background, ..self }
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
            _ => unreachable!("made from a few colors"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_is_readable_in_light_and_dark() {
        // Of an own color every sixth of the circle, and what has none.
        let own =
            [0xFF0000, 0xFFFF00, 0x00FF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFFFFFF, 0, 0x808080];
        let ready = Palette::ALL.into_iter().filter(|p| *p != Palette::Custom).map(|p| (p, 0));
        let looks = ready.chain(own.map(|accent| (Palette::Custom, accent)));
        let looks = looks.flat_map(|look| Ground::ALL.map(|ground| (look, ground)));
        let looks = looks.flat_map(|((palette, accent), ground)| {
            [false, true].map(|dark| Paint { palette, ground, accent, dark })
        });
        for (paint, design) in looks.flat_map(|p| [(p, Design::Panel), (p, Design::Stage)]) {
            let c = Colors::new(paint, design);
            let theme = Theme::new(paint, design);
            let tint = theme.tint();
            for ground in [theme.background, theme.sidebar, theme.surface, theme.tinted(tint)] {
                let found = contrast(written(tint), written(ground));
                assert!(found >= 3., "{paint:?}, {design:?}: icon {tint:?}: {found:.2}");
            }
            let grounds = [c.background, c.sidebar, c.surface, c.fill];
            let on_grounds = |text| grounds.map(|ground| (text, ground));
            let mut texts = vec![on_grounds(c.text), on_grounds(c.warning)];
            texts.push(on_grounds(c.text_muted));
            let more =
                [(c.on_accent, c.accent), (c.on_warning, c.warning_subtle), (c.on_map, c.map)];
            for (text, ground) in texts.into_iter().flatten().chain(more) {
                let found = contrast(text, ground);
                assert!(
                    found >= 4.5,
                    "{paint:?}, {design:?}: {text:06X} on {ground:06X}: {found:.2}"
                );
            }
            // Bars, switches and the line of a chart.
            for ground in [c.background, c.surface, c.fill] {
                for color in [c.accent, c.quiet_accent] {
                    let found = contrast(color, ground);
                    assert!(
                        found >= 3.,
                        "{paint:?}, {design:?}: {color:06X} on {ground:06X}: {found:.2}"
                    );
                }
            }
        }
    }
}
