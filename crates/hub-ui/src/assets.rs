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
    "art-gamepad-body",
    "art-gamepad-lines",
    "art-graphics-body",
    "art-graphics-lines",
    "art-headset-body",
    "art-headset-lines",
    "art-keyboard-body",
    "art-keyboard-lines",
    "art-lighting-body",
    "art-lighting-lines",
    "art-memory-body",
    "art-memory-lines",
    "art-mouse-body",
    "art-mouse-lines",
    "bolt",
    "check",
    "dashboard",
    "desk",
    "device",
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
        DeviceKind::Other => "device.svg",
    }
}

/// Body and lines of the drawing, with its width divided by its height.
pub fn drawing(kind: DeviceKind) -> Option<(&'static str, &'static str, f32)> {
    Some(match kind {
        DeviceKind::Mouse => ("art-mouse-body.svg", "art-mouse-lines.svg", 70. / 128.),
        DeviceKind::Keyboard => ("art-keyboard-body.svg", "art-keyboard-lines.svg", 324. / 136.),
        DeviceKind::Headset => ("art-headset-body.svg", "art-headset-lines.svg", 174. / 184.),
        DeviceKind::Gamepad => ("art-gamepad-body.svg", "art-gamepad-lines.svg", 164. / 112.),
        DeviceKind::Lighting => ("art-lighting-body.svg", "art-lighting-lines.svg", 1.),
        DeviceKind::Memory => ("art-memory-body.svg", "art-memory-lines.svg", 160. / 100.),
        DeviceKind::Graphics => ("art-graphics-body.svg", "art-graphics-lines.svg", 230. / 110.),
        _ => return None,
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
    let Some((_, lines, _)) = drawing(kind) else { return Vec::new() };
    match kind {
        DeviceKind::Gamepad => {
            let place = [60. / 164., 7. / 112., 44. / 164., 4. / 112.];
            vec![Led { place, position: 0. }]
        }
        // Effects cross these from left to right.
        DeviceKind::Keyboard | DeviceKind::Memory | DeviceKind::Graphics => {
            let led =
                |place: [f32; 4]| Led { place, position: f64::from(place[0] + place[2] / 2.) };
            filled_boxes(lines).into_iter().map(led).collect()
        }
        // And follow the strips around the board.
        DeviceKind::Lighting => {
            let boxes = filled_boxes(lines);
            let last = (boxes.len().max(2) - 1) as f64;
            let led = |(i, place)| Led { place, position: i as f64 / last };
            boxes.into_iter().enumerate().map(led).collect()
        }
        _ => Vec::new(),
    }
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
            Other,
        ] {
            assert!(Assets.load(icon(kind)).unwrap().is_some());
            if let Some((body, lines, _)) = drawing(kind) {
                assert!(Assets.load(body).unwrap().is_some());
                assert!(Assets.load(lines).unwrap().is_some());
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
            DeviceKind::Gamepad,
            DeviceKind::Lighting,
            DeviceKind::Keyboard,
            DeviceKind::Memory,
            DeviceKind::Graphics,
        ]
        .map(count);
        assert_eq!(counts, [1, 30, 82, 16, 12]);
        assert_eq!(count(DeviceKind::Mouse), 0);
    }
}
