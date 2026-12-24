use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};
use hub_core::DeviceKind;

macro_rules! assets {
    ($($name:literal),* $(,)?) => {
        const FILES: &[(&str, &[u8])] =
            &[$((concat!($name, ".svg"), include_bytes!(concat!("../assets/", $name, ".svg")))),*];
    };
}

assets!(
    "art-cooler-body",
    "art-cooler-lines",
    "art-cooler-shade",
    "art-display-body",
    "art-display-lines",
    "art-display-shade",
    "art-gamepad-body",
    "art-gamepad-lines",
    "art-gamepad-shade",
    "art-graphics-body",
    "art-graphics-lines",
    "art-graphics-shade",
    "art-headset-body",
    "art-headset-lines",
    "art-headset-shade",
    "art-keyboard-body",
    "art-keyboard-lines",
    "art-keyboard-shade",
    "art-lighting-body",
    "art-lighting-lines",
    "art-lighting-shade",
    "art-memory-body",
    "art-memory-lines",
    "art-memory-shade",
    "art-microphone-body",
    "art-microphone-lines",
    "art-microphone-shade",
    "art-mouse-body",
    "art-mouse-lines",
    "art-mouse-shade",
    "art-strip-body",
    "art-strip-lines",
    "art-strip-shade",
    "bolt",
    "check",
    "dashboard",
    "desk",
    "device",
    "disk",
    "display",
    "down",
    "fan",
    "gamepad",
    "graphics",
    "headset",
    "keyboard",
    "lighting",
    "memory",
    "microphone",
    "moon",
    "mouse",
    "next",
    "plus",
    "settings",
    "sidebar",
    "sun",
    "warning",
    "window-close",
    "window-max",
    "window-min",
    "window-restore",
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(FILES.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub fn icon(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "mouse.svg",
        DeviceKind::Keyboard => "keyboard.svg",
        DeviceKind::Headset => "headset.svg",
        DeviceKind::Gamepad => "gamepad.svg",
        DeviceKind::Microphone => "microphone.svg",
        DeviceKind::Lighting => "lighting.svg",
        DeviceKind::Display => "display.svg",
        DeviceKind::Memory => "memory.svg",
        DeviceKind::Graphics => "graphics.svg",
        DeviceKind::Cooler => "fan.svg",
        DeviceKind::Strip => "lighting.svg",
        DeviceKind::Other => "device.svg",
    }
}

/// The layers of a drawing, from the lowest one. Each has one color.
#[derive(Clone, Copy)]
pub struct Drawing {
    pub body: &'static str,
    pub shade: &'static str,
    /// Also has the lights.
    pub lines: &'static str,
    /// The width divided by the height.
    pub ratio: f32,
}

macro_rules! drawing {
    ($name:literal, $width:literal, $height:literal) => {
        Drawing {
            body: concat!("art-", $name, "-body.svg"),
            shade: concat!("art-", $name, "-shade.svg"),
            lines: concat!("art-", $name, "-lines.svg"),
            ratio: $width / $height,
        }
    };
}

pub fn drawing(kind: DeviceKind) -> Option<Drawing> {
    Some(match kind {
        DeviceKind::Mouse => drawing!("mouse", 70., 128.),
        DeviceKind::Keyboard => drawing!("keyboard", 324., 136.),
        DeviceKind::Headset => drawing!("headset", 174., 184.),
        DeviceKind::Gamepad => drawing!("gamepad", 164., 112.),
        DeviceKind::Microphone => drawing!("microphone", 104., 184.),
        DeviceKind::Lighting => drawing!("lighting", 204., 204.),
        DeviceKind::Display => drawing!("display", 224., 164.),
        DeviceKind::Memory => drawing!("memory", 160., 100.),
        DeviceKind::Graphics => drawing!("graphics", 230., 110.),
        DeviceKind::Cooler => drawing!("cooler", 152., 152.),
        DeviceKind::Strip => drawing!("strip", 244., 64.),
        DeviceKind::Other => return None,
    })
}

/// A light in the drawing of a device.
pub struct Led {
    /// Left, top, width and height, as fractions of the drawing.
    pub place: [f32; 4],
    /// Where effects see it, from 0 to 1.
    pub position: f64,
}

pub fn leds(kind: DeviceKind) -> Vec<Led> {
    let Some(drawing) = drawing(kind) else { return Vec::new() };
    let boxes = filled_boxes(drawing.lines);
    let last = (boxes.len().max(2) - 1) as f64;
    let led = |(i, place): (usize, [f32; 4])| {
        let position = match kind {
            // Effects follow the strips around the board and the ring of a fan.
            DeviceKind::Lighting | DeviceKind::Cooler => i as f64 / last,
            // From the front to the back.
            DeviceKind::Mouse => f64::from(place[1] + place[3] / 2.),
            // And cross the others from left to right.
            _ => f64::from(place[0] + place[2] / 2.),
        };
        Led { place, position }
    };
    boxes.into_iter().enumerate().map(led).collect()
}

/// The filled rectangles of a drawing, which are its keys or lights.
fn filled_boxes(path: &str) -> Vec<[f32; 4]> {
    let file = FILES.iter().find(|(name, _)| *name == path);
    let text = file.and_then(|(_, bytes)| std::str::from_utf8(bytes).ok()).unwrap_or_default();
    let value = |tag: &str, name: &str| -> Option<f32> {
        let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        tag[start..].split('"').next()?.parse().ok()
    };
    let view = text.split("viewBox=\"").nth(1).and_then(|t| t.split('"').next()).unwrap_or("");
    let view: Vec<f32> = view.split(' ').filter_map(|n| n.parse().ok()).collect();
    let &[left, top, width, height] = &view[..] else { return Vec::new() };
    text.split("<rect fill=")
        .skip(1)
        .filter_map(|tag| {
            let [x, y, w, h] = ["x", "y", "width", "height"].map(|name| value(tag, name));
            Some([(x? - left) / width, (y? - top) / height, w? / width, h? / height])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_referenced_asset_exists() {
        use DeviceKind::*;
        for kind in [
            Mouse, Keyboard, Headset, Gamepad, Microphone, Lighting, Display, Memory, Graphics,
            Cooler, Strip, Other,
        ] {
            assert!(Assets.load(icon(kind)).unwrap().is_some());
            if let Some(d) = drawing(kind) {
                for layer in [d.body, d.shade, d.lines] {
                    assert!(Assets.load(layer).unwrap().is_some());
                }
            }
        }
    }

    #[test]
    fn every_light_is_inside_its_drawing() {
        let count = |kind| {
            let leds = leds(kind);
            for led in &leds {
                let [x, y, w, h] = led.place;
                assert!(x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1. && y + h <= 1.);
                assert!((0. ..=1.).contains(&led.position));
            }
            leds.len()
        };
        let counts = [
            (DeviceKind::Gamepad, 1),
            (DeviceKind::Lighting, 30),
            (DeviceKind::Keyboard, 82),
            (DeviceKind::Memory, 16),
            (DeviceKind::Graphics, 12),
            (DeviceKind::Mouse, 3),
            (DeviceKind::Headset, 2),
            (DeviceKind::Microphone, 1),
            (DeviceKind::Display, 10),
            (DeviceKind::Cooler, 20),
            (DeviceKind::Strip, 8),
            (DeviceKind::Other, 0),
        ];
        for (kind, lights) in counts {
            assert_eq!(count(kind), lights, "{kind:?}");
        }
    }
}
