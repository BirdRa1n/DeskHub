//! Light settings and the software effects.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Self = Self(0, 0, 0);

    /// Reads `RRGGBB`, with or without a leading `#`.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#').unwrap_or(text);
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        Some(Self((value >> 16) as u8, (value >> 8) as u8, value as u8))
    }

    pub fn hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }

    /// A pure color. The hue is in turns: 0 is red, 1/3 green, 2/3 blue.
    pub fn from_hue(hue: f64) -> Self {
        let channel = |shift: f64| {
            let distance = ((hue + shift).rem_euclid(1.0) * 6.0 - 3.0).abs();
            ((distance - 1.0).clamp(0.0, 1.0) * 255.0).round() as u8
        };
        Self(channel(0.0), channel(2.0 / 3.0), channel(1.0 / 3.0))
    }

    /// In turns; 0 for grays, which have none.
    pub fn hue(self) -> f64 {
        let [r, g, b] = [self.0, self.1, self.2].map(f64::from);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let range = max - min;
        if range == 0.0 {
            return 0.0;
        }
        let sixths = match max {
            m if m == r => (g - b) / range,
            m if m == g => (b - r) / range + 2.0,
            _ => (r - g) / range + 4.0,
        };
        (sixths / 6.0).rem_euclid(1.0)
    }

    pub fn scale(self, factor: f64) -> Self {
        let channel = |c: u8| (f64::from(c) * factor.clamp(0.0, 1.0)).round() as u8;
        Self(channel(self.0), channel(self.1), channel(self.2))
    }

    /// The same saturation and value with the hue moved by `turns`.
    fn shift(self, turns: f64) -> Self {
        let max = self.0.max(self.1).max(self.2);
        let min = self.0.min(self.1).min(self.2);
        let pure = Self::from_hue(self.hue() + turns);
        let mix = |c: u8| {
            let range = f64::from(max - min);
            (f64::from(min) + range * f64::from(c) / 255.0).round() as u8
        };
        Self(mix(pure.0), mix(pure.1), mix(pure.2))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Static,
    /// From the color to one of its neighbors.
    Gradient,
    /// The charge of the device itself.
    Battery,
    Breathing,
    Wave,
    Rainbow,
    Sparkle,
    Off,
}

impl Effect {
    pub const ALL: [Self; 8] = [
        Self::Static,
        Self::Gradient,
        Self::Battery,
        Self::Breathing,
        Self::Wave,
        Self::Rainbow,
        Self::Sparkle,
        Self::Off,
    ];

    pub fn is_animated(self) -> bool {
        matches!(self, Self::Breathing | Self::Wave | Self::Rainbow | Self::Sparkle)
    }

    /// Looks different at each position, so its direction matters.
    pub fn is_directed(self) -> bool {
        matches!(self, Self::Gradient | Self::Wave | Self::Rainbow)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Right,
    Left,
    Down,
    Up,
}

impl Direction {
    pub const ALL: [Self; 4] = [Self::Right, Self::Left, Self::Down, Self::Up];
}

/// What the user chose for one device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub effect: Effect,
    pub color: Rgb,
    /// Percent.
    pub brightness: u8,
    /// Percent.
    pub speed: u8,
    /// For devices that take it, and across the desk.
    #[serde(default)]
    pub direction: Direction,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            effect: Effect::Static,
            color: Rgb(0x2F, 0x6B, 0xFF),
            brightness: 100,
            speed: 40,
            direction: Direction::Right,
        }
    }
}

impl Lighting {
    /// The color with the brightness applied.
    pub fn dimmed(&self) -> Rgb {
        self.color.scale(f64::from(self.brightness) / 100.0)
    }
}

/// An effect that a device can show, and the settings that change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supported {
    pub effect: Effect,
    pub color: bool,
    pub brightness: bool,
    pub speed: bool,
}

impl Supported {
    /// The effects of `frame`.
    pub fn software() -> Vec<Self> {
        let supported = |effect: Effect| Self {
            effect,
            color: !matches!(effect, Effect::Rainbow | Effect::Battery | Effect::Off),
            brightness: effect != Effect::Off,
            speed: effect.is_animated(),
        };
        Effect::ALL.map(supported).into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    pub leds: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightStatus {
    /// Nothing was sent since the agent started.
    #[default]
    Idle,
    Applied,
    /// Another program controls the lights of this device.
    InUse(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lights {
    pub effects: Vec<Supported>,
    /// The device runs its effects and remembers the last one without this app.
    pub onboard: bool,
    /// Known once the device was opened.
    pub zones: Vec<Zone>,
    /// `None` until the user chooses: the device is then left alone.
    pub lighting: Option<Lighting>,
    pub status: LightStatus,
}

impl Lights {
    pub fn supported(&self, effect: Effect) -> Option<Supported> {
        self.effects.iter().copied().find(|s| s.effect == effect)
    }

    /// The same, or with the most similar effect that the device has.
    pub fn nearest(&self, lighting: Lighting) -> Lighting {
        nearest(&self.effects, lighting)
    }
}

pub fn nearest(effects: &[Supported], lighting: Lighting) -> Lighting {
    let moving = lighting.effect.is_animated().then_some(Effect::Breathing);
    let choices = [Some(lighting.effect), moving, Some(Effect::Static)];
    let has = |effect: &Effect| effects.iter().any(|s| s.effect == *effect);
    let effect = choices.into_iter().flatten().find(has).unwrap_or(lighting.effect);
    Lighting { effect, ..lighting }
}

/// Colors at `positions`, each from 0 (start) to 1 (end), `seconds` after the effect started.
/// `battery` is a percentage.
pub fn frame(
    lighting: &Lighting,
    battery: Option<u8>,
    positions: &[f64],
    seconds: f64,
) -> Vec<Rgb> {
    let brightness = f64::from(lighting.brightness) / 100.0;
    // From 20 to 2 seconds per cycle.
    let phase = seconds * (0.05 + f64::from(lighting.speed) / 100.0 * 0.45);
    let color = lighting.color;
    let at = |(led, &x): (usize, &f64)| match lighting.effect {
        Effect::Off => Rgb::BLACK,
        Effect::Static => color,
        Effect::Gradient => color.shift(x * 0.15),
        Effect::Battery => match battery.map(|b| f64::from(b.min(100)) / 100.0) {
            Some(level) if positions.len() == 1 || x <= level => Rgb::from_hue(level / 3.0),
            _ => Rgb::BLACK,
        },
        Effect::Breathing => color.scale(0.5 - 0.5 * (phase * TAU).cos()),
        Effect::Wave => color.scale(0.55 + 0.45 * ((x - phase) * TAU).cos()),
        Effect::Rainbow => Rgb::from_hue(x - phase),
        Effect::Sparkle => {
            let steps = phase * 6.0 + random(led as u64, 0);
            let lit = random(led as u64, 1 + steps as u64) > 0.6;
            if lit { color.scale(1.0 - steps.fract()) } else { Rgb::BLACK }
        }
    };
    positions.iter().enumerate().map(at).map(|c| c.scale(brightness)).collect()
}

/// Always the same number from 0 to 1 for the same input (SplitMix64).
fn random(a: u64, b: u64) -> f64 {
    let mut z = (a << 32 ^ b).wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as f64 / u64::MAX as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_convert_both_ways() {
        assert_eq!(Rgb::parse("#2f6bff"), Some(Rgb(0x2F, 0x6B, 0xFF)));
        assert_eq!(Rgb(0x2F, 0x6B, 0xFF).hex(), "2F6BFF");
        for wrong in ["", "#12345", "1234567", "+12345", "ação"] {
            assert_eq!(Rgb::parse(wrong), None, "{wrong}");
        }
        let hues = [0.0, 1.0 / 3.0, 2.0 / 3.0].map(Rgb::from_hue);
        assert_eq!(hues, [Rgb(255, 0, 0), Rgb(0, 255, 0), Rgb(0, 0, 255)]);
        for hue in [0.1, 0.45, 0.8] {
            assert!((Rgb::from_hue(hue).hue() - hue).abs() < 0.01);
        }
        assert_eq!(Rgb(90, 90, 90).shift(0.3), Rgb(90, 90, 90));
    }

    fn show(effect: Effect, brightness: u8, leds: usize, battery: Option<u8>, t: f64) -> Vec<Rgb> {
        let lighting = Lighting { effect, brightness, ..Default::default() };
        let positions: Vec<_> = (0..leds).map(|i| i as f64 / leds as f64).collect();
        frame(&lighting, battery, &positions, t)
    }

    #[test]
    fn only_animated_effects_change_with_time() {
        for effect in Effect::ALL {
            let moves = (0..40).any(|i| {
                show(effect, 100, 6, Some(50), f64::from(i) / 4.0)
                    != show(effect, 100, 6, Some(50), 0.0)
            });
            assert_eq!(moves, effect.is_animated(), "{effect:?}");
        }
    }

    #[test]
    fn a_missing_effect_becomes_a_similar_one() {
        let effects: Vec<_> = Supported::software()
            .into_iter()
            .filter(|s| matches!(s.effect, Effect::Static | Effect::Breathing | Effect::Wave))
            .collect();
        for (asked, shown) in [
            (Effect::Wave, Effect::Wave),
            (Effect::Sparkle, Effect::Breathing),
            (Effect::Gradient, Effect::Static),
        ] {
            let asked = Lighting { effect: asked, speed: 7, ..Default::default() };
            assert_eq!(nearest(&effects, asked), Lighting { effect: shown, ..asked });
        }
    }

    #[test]
    fn no_brightness_is_dark_and_full_brightness_is_the_exact_color() {
        for effect in Effect::ALL {
            assert!(show(effect, 0, 6, Some(80), 1.3).iter().all(|c| *c == Rgb::BLACK));
        }
        let color = Lighting::default().color;
        assert_eq!(show(Effect::Static, 100, 2, None, 0.0), [color, color]);
    }

    #[test]
    fn battery_shows_as_length_or_as_color_on_a_single_led() {
        let lit = |b| {
            let frame = show(Effect::Battery, 100, 10, b, 0.0);
            frame.iter().filter(|c| **c != Rgb::BLACK).count()
        };
        assert_eq!((lit(Some(45)), lit(Some(100)), lit(None)), (5, 10, 0));
        assert_eq!(show(Effect::Battery, 100, 1, Some(0), 0.0), [Rgb(255, 0, 0)]);
        assert_eq!(show(Effect::Battery, 100, 1, Some(100), 0.0), [Rgb(0, 255, 0)]);
    }
}
