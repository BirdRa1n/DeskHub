//! Finds the effects of this app among the modes that a controller of OpenRGB has.

use hub_core::{Direction, Effect, Lighting, Rgb, Supported};
use serde::Deserialize;

use crate::packed;

// `MODE_FLAG_*`, `MODE_DIRECTION_*` and `MODE_COLORS_*` of OpenRGB.
const SPEED: u32 = 1 << 0;
const LEFT_RIGHT: u32 = 1 << 1;
const UP_DOWN: u32 = 1 << 2;
const BRIGHTNESS: u32 = 1 << 4;
const LED_COLORS: u32 = 1 << 5;
const MODE_COLORS: u32 = 1 << 6;
const SAVES_ITSELF: u32 = 1 << 9;

const NO_COLORS: u32 = 0;
const PER_LED: u32 = 1;
const OF_THE_MODE: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Mode {
    pub name: String,
    pub flags: u32,
    /// Slowest and fastest. The numbers can go down.
    pub speed: (u32, u32),
    pub brightness: (u32, u32),
    /// Fewest and most.
    pub colors: (u32, u32),
}

impl Mode {
    fn is_colored(&self) -> bool {
        self.flags & (LED_COLORS | MODE_COLORS) != 0
    }
}

#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
pub struct Look {
    brightness: u32,
    speed: u32,
    direction: u32,
    color_mode: u32,
}

#[derive(Debug)]
pub struct Command {
    pub mode: usize,
    pub look: Look,
    /// Those of the mode, if it has its own.
    pub colors: Vec<u32>,
    /// For every LED.
    pub color: u32,
}

/// The mode in which this program sends every frame, if there is one that saves nothing.
#[allow(dead_code)] // only for USB devices
pub fn direct(modes: &[Mode]) -> Option<usize> {
    let usable = |m: &Mode| m.flags & LED_COLORS != 0 && m.flags & SAVES_ITSELF == 0;
    modes.iter().position(|m| m.name == "Direct" && usable(m))
}

/// The names for each effect across the controllers, the best first.
fn names(effect: Effect) -> &'static [&'static str] {
    match effect {
        Effect::Static => &["Static", "Direct", "Custom"],
        Effect::Breathing => &["Breathing", "Breath", "Pulse", "Color Pulse"],
        Effect::Wave => &["Wave", "Color Wave", "Chase Fade"],
        Effect::Rainbow => {
            &["Rainbow Wave", "Rainbow", "Spectrum Cycle", "Color Cycle", "Spectrum"]
        }
        Effect::Sparkle => &["Random Flicker", "Raindrop"],
        Effect::Off => &["Off"],
        Effect::Gradient | Effect::Battery => &[],
    }
}

fn find(modes: &[Mode], effect: Effect) -> Option<usize> {
    let named = names(effect).iter().filter_map(|name| modes.iter().position(|m| m.name == *name));
    let usable = |at: &usize| effect != Effect::Static || modes[*at].is_colored();
    let mut named: Vec<_> = named.filter(usable).collect();
    // A mode that saves each change wears the memory of the device.
    named.sort_by_key(|&at| modes[at].flags & SAVES_ITSELF);
    match named.first() {
        // Black is as good.
        None if effect == Effect::Off => find(modes, Effect::Static),
        first => first.copied(),
    }
}

pub fn supported(modes: &[Mode], effect: Effect) -> Option<Supported> {
    let mode = &modes[find(modes, effect)?];
    let color = mode.is_colored() && effect != Effect::Off;
    Some(Supported {
        effect,
        color,
        // Without a color it cannot be part of it.
        brightness: effect != Effect::Off && (color || mode.flags & BRIGHTNESS != 0),
        speed: effect.is_animated() && mode.flags & SPEED != 0,
    })
}

/// Whether one of the modes that are used here saves itself.
pub fn remembers(modes: &[Mode]) -> bool {
    let used = Effect::ALL.into_iter().filter_map(|e| find(modes, e));
    used.into_iter().any(|at| modes[at].flags & SAVES_ITSELF != 0)
}

pub fn command(modes: &[Mode], lighting: &Lighting) -> Option<Command> {
    let at = find(modes, lighting.effect)?;
    let mode = &modes[at];
    let between = |(from, to): (u32, u32), percent: u8| {
        let (from, to) = (i64::from(from), i64::from(to));
        (from + (to - from) * i64::from(percent.min(100)) / 100) as u32
    };
    let has = |flag| mode.flags & flag != 0;
    let color = packed(if lighting.effect == Effect::Off { Rgb::BLACK } else { lighting.dimmed() });
    let color_mode = match () {
        () if has(LED_COLORS) => PER_LED,
        () if has(MODE_COLORS) => OF_THE_MODE,
        () => NO_COLORS,
    };
    let count = match color_mode {
        OF_THE_MODE => mode.colors.0.max(1).min(mode.colors.1.max(1)) as usize,
        _ => 0,
    };
    // Where an effect goes from one color to others, it goes to darkness.
    let rest = if lighting.effect == Effect::Static { color } else { 0 };
    let colors = (0..count).map(|i| if i == 0 { color } else { rest }).collect();
    let direction = match lighting.direction {
        Direction::Right if has(LEFT_RIGHT) => 1,
        Direction::Down if has(UP_DOWN) => 3,
        Direction::Up if has(UP_DOWN) => 2,
        Direction::Down if has(LEFT_RIGHT) => 1,
        Direction::Right if has(UP_DOWN) => 3,
        Direction::Left if has(UP_DOWN) && !has(LEFT_RIGHT) => 2,
        _ => 0,
    };
    let look = Look {
        // The color already has it.
        brightness: between(
            mode.brightness,
            if color_mode == NO_COLORS { lighting.brightness } else { 100 },
        ),
        speed: between(mode.speed, lighting.speed),
        direction,
        color_mode,
    };
    Some(Command { mode: at, look, colors, color })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn mode(name: &str, flags: u32) -> Mode {
        Mode { name: name.into(), flags, speed: (0, 0), brightness: (0, 0), colors: (0, 0) }
    }

    /// Most of `RGBController_ENESMBus.cpp`, where a speed of 0 is the fastest.
    pub fn ene() -> Vec<Mode> {
        let moving = |name, flags| Mode { speed: (4, 0), ..mode(name, flags | SPEED) };
        vec![
            mode("Direct", LED_COLORS),
            mode("Off", 0),
            mode("Static", LED_COLORS),
            moving("Breathing", LED_COLORS),
            moving("Spectrum Cycle", 0),
            moving("Rainbow", LEFT_RIGHT),
            moving("Chase Fade", LED_COLORS | LEFT_RIGHT),
            moving("Random Flicker", 0),
        ]
    }

    /// Part of `RGBController_CorsairDRAM.cpp`.
    fn corsair() -> Vec<Mode> {
        let moving = |name, flags| Mode {
            speed: (0, 2),
            brightness: (0, 255),
            colors: (2, 2),
            ..mode(name, flags | SPEED | SAVES_ITSELF)
        };
        vec![
            mode("Custom", LED_COLORS | SAVES_ITSELF),
            mode("Direct", LED_COLORS),
            moving("Color Pulse", MODE_COLORS | BRIGHTNESS),
            moving("Rainbow Wave", LEFT_RIGHT | UP_DOWN),
        ]
    }

    fn effects(modes: &[Mode]) -> Vec<Effect> {
        Effect::ALL.into_iter().filter(|e| supported(modes, *e).is_some()).collect()
    }

    #[test]
    fn names_the_effects_that_a_controller_has() {
        use Effect::*;
        assert_eq!(effects(&ene()), [Static, Breathing, Wave, Rainbow, Sparkle, Off]);
        assert_eq!(effects(&corsair()), [Static, Breathing, Rainbow, Off]);
        let rainbow = supported(&ene(), Rainbow).unwrap();
        assert!(!rainbow.color && !rainbow.brightness && rainbow.speed);
        assert_eq!((remembers(&ene()), remembers(&corsair())), (false, true));
        let fixed = [mode("Static", 0), mode("Off", 0)];
        assert_eq!(effects(&fixed), [Off], "a color cannot be chosen");
    }

    #[test]
    fn builds_the_command() {
        let color = Rgb(200, 100, 50);
        let of = |modes: &[Mode], effect, speed| {
            let lighting = Lighting { effect, color, brightness: 50, speed, ..Default::default() };
            command(modes, &lighting).unwrap()
        };
        let still = of(&ene(), Effect::Static, 0);
        assert_eq!((still.mode, still.color, still.look.color_mode), (2, 0x19_3264, PER_LED));
        assert!(still.colors.is_empty());

        let speeds = [0, 50, 100].map(|s| of(&ene(), Effect::Rainbow, s).look.speed);
        assert_eq!(speeds, [4, 2, 0]);
        assert_eq!(of(&ene(), Effect::Rainbow, 0).look.direction, 1);

        let pulse = of(&corsair(), Effect::Breathing, 100);
        assert_eq!((&pulse.colors[..], pulse.look.brightness), (&[0x19_3264, 0][..], 255));
        // Has no mode for it.
        let off = of(&corsair(), Effect::Off, 0);
        assert_eq!((off.mode, off.color), (1, 0));
        let gradient = Lighting { effect: Effect::Gradient, ..Default::default() };
        assert!(command(&ene(), &gradient).is_none());
    }
}
