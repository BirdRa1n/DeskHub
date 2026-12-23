//! ASRock Polychrome USB, the light controller of ASRock motherboards.
//! Ported from OpenRGB (GPL-2.0-or-later), see `docs/protocols/asrock.md`.
//!
//! The controller keeps every change after power off, so it only gets whole effects, never
//! frames.

use std::time::Duration;

use anyhow::{Context, Result, ensure};
use hub_core::{Effect, HidInfo, Lighting, Supported, Zone};
use hub_transport::{HidDevice, HidTransport};

use crate::light::{Light, LightDriver};

const SET_ZONE: u8 = 0x10;
const READ_CONFIG: u8 = 0x14;

const AVAILABLE_ZONES: u8 = 0x01;
const LED_COUNTS: u8 = 0x02;
const SWAPPED_ZONES: u8 = 0x03;

/// LED count of a zone that the board does not have.
const ABSENT: u8 = 0x1E;

const ZONES: [&str; 8] = [
    "RGB header 1",
    "RGB header 2",
    "Addressable header 1",
    "Addressable header 2",
    "Chipset",
    "I/O cover",
    "Board",
    "Audio or addressable header 3",
];

fn mode(effect: Effect) -> Option<u8> {
    Some(match effect {
        Effect::Off => 0x00,
        Effect::Static => 0x01,
        Effect::Breathing => 0x02,
        Effect::Wave => 0x07,
        Effect::Rainbow => 0x0E,
        _ => return None,
    })
}

pub struct Polychrome;

impl LightDriver for Polychrome {
    fn matches(&self, info: &HidInfo) -> bool {
        info.vid == 0x26CE && matches!(info.pid, 0x01A2 | 0x01A6)
    }

    fn effects(&self) -> Vec<Supported> {
        let colored = |e| matches!(e, Effect::Static | Effect::Breathing);
        Effect::ALL
            .into_iter()
            .filter(|&e| mode(e).is_some())
            // There is no brightness: it is part of the color.
            .map(|effect| Supported {
                effect,
                color: colored(effect),
                brightness: colored(effect),
                speed: effect.is_animated(),
            })
            .collect()
    }

    fn onboard(&self) -> bool {
        true
    }

    fn rivals(&self) -> &'static [(&'static str, &'static str)] {
        &[("AsrPolychromeRGB", "ASRock Polychrome")]
    }

    fn open(&self, transport: &dyn HidTransport, info: &HidInfo) -> Result<Box<dyn Light>> {
        Ok(Box::new(Board::open(transport.open(info)?)?))
    }
}

struct BoardZone {
    index: u8,
    leds: u8,
    /// Takes red before green; the others take green first.
    red_first: bool,
}

struct Board {
    device: Box<dyn HidDevice>,
    zones: Vec<BoardZone>,
}

impl Board {
    fn open(device: Box<dyn HidDevice>) -> Result<Self> {
        let counts = read_config(&*device, LED_COUNTS)?;
        let swapped = read_config(&*device, SWAPPED_ZONES)?[4];
        let available = read_config(&*device, AVAILABLE_ZONES)?[4];
        let zones: Vec<_> = (0..8u8)
            .map(|index| BoardZone {
                index,
                leds: counts[4 + usize::from(index)],
                red_first: swapped >> index & 1 == 1,
            })
            .filter(|z| available >> z.index & 1 == 1 && z.leds != ABSENT && z.leds != 0)
            .collect();
        ensure!(!zones.is_empty(), "the board reports no lights");
        Ok(Self { device, zones })
    }
}

impl Light for Board {
    fn zones(&self) -> Vec<Zone> {
        let zone =
            |z: &BoardZone| Zone { name: ZONES[usize::from(z.index)].into(), leds: z.leds.into() };
        self.zones.iter().map(zone).collect()
    }

    fn apply(&self, lighting: &Lighting) -> Result<()> {
        let mode = mode(lighting.effect).context("the board does not have this effect")?;
        let color = lighting.dimmed();
        let speed = 255 - (u16::from(lighting.speed.min(100)) * 255 / 100) as u8; // 0 is fastest
        for zone in &self.zones {
            let (first, second) =
                if zone.red_first { (color.0, color.1) } else { (color.1, color.0) };
            let request = [SET_ZONE, 0, zone.index, mode, first, second, color.2, speed, 0xFF];
            exchange(&*self.device, &request)?;
        }
        Ok(())
    }
}

fn read_config(device: &dyn HidDevice, what: u8) -> Result<[u8; 64]> {
    let answer = exchange(device, &[READ_CONFIG, 0, what])?;
    // Every program that has the device open gets the answers of all of them.
    ensure!(answer[3] == what, "the light controller answered something else");
    Ok(answer)
}

/// Every request is answered. The answer has its first value at byte 4.
fn exchange(device: &dyn HidDevice, request: &[u8]) -> Result<[u8; 64]> {
    let mut report = [0; 65]; // byte 0 is the report id
    report[1..=request.len()].copy_from_slice(request);
    device.write(&report)?;
    let mut answer = [0; 64];
    let len = device.read(&mut answer, Duration::from_millis(500))?;
    ensure!(len >= 12, "the light controller did not answer");
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hub_core::Rgb;

    use super::*;
    use crate::testing::{Fake, hid, report};

    type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

    /// Two zones: an RGB header that takes green first, and an I/O cover that takes red first.
    fn board() -> (Fake, Sent) {
        let sent = Sent::default();
        let log = sent.clone();
        let fake = Fake::new(move |_, request| {
            assert_eq!((request.len(), request[0]), (65, 0));
            let answer: &[u8] = match (request[1], request[3]) {
                (READ_CONFIG, LED_COUNTS) => &[1, 0x1E, 80, 0, 0x1E, 6, 0x1E, 0x1E],
                (READ_CONFIG, SWAPPED_ZONES) => &[0b0010_0000],
                (READ_CONFIG, AVAILABLE_ZONES) => &[0b0010_1011],
                (SET_ZONE, _) => {
                    log.borrow_mut().push(request[1..11].to_vec());
                    &[]
                }
                other => panic!("must not send {other:x?}"),
            };
            Some(vec![report(64, &[&[0, 0, 0, request[3]], answer].concat())])
        });
        (fake, sent)
    }

    fn info() -> HidInfo {
        hid(0x26CE, 0x01A2, (1, 0), (65, 65, 0))
    }

    #[test]
    fn sets_only_the_zones_that_the_board_has() {
        let (fake, sent) = board();
        let board = Polychrome.open(&fake, &info()).unwrap();
        let names: Vec<_> = board.zones().into_iter().map(|z| (z.name, z.leds)).collect();
        assert_eq!(names, [("RGB header 1".into(), 1), ("I/O cover".into(), 6)]);
        assert!(sent.borrow().is_empty(), "opening must change nothing");

        let color = Rgb(0x10, 0x20, 0x30);
        let lighting = Lighting { color, brightness: 50, speed: 100, ..Default::default() };
        board.apply(&lighting).unwrap();
        assert_eq!(
            *sent.borrow(),
            [
                [0x10, 0, 0, 1, 0x10, 0x08, 0x18, 0, 0xFF, 0],
                [0x10, 0, 5, 1, 0x08, 0x10, 0x18, 0, 0xFF, 0],
            ]
        );
    }

    #[test]
    fn refuses_frames_and_effects_that_it_does_not_have() {
        let (fake, sent) = board();
        let board = Polychrome.open(&fake, &info()).unwrap();
        assert!(board.write(&[Rgb::BLACK; 7]).is_err());
        let sparkle = Lighting { effect: Effect::Sparkle, ..Default::default() };
        assert!(board.apply(&sparkle).is_err());
        assert!(sent.borrow().is_empty());
        assert!(Polychrome.effects().iter().all(|s| mode(s.effect).is_some()));
    }

    /// Answers of a B550M Legendary.
    #[test]
    fn reads_a_real_board() {
        let fake = Fake::new(|_, request| {
            let answer: &[u8] = match request[3] {
                AVAILABLE_ZONES => &[0, 0, 0, 1, 0x4F],
                LED_COUNTS => &[0, 0, 0, 2, 1, 1, 0x50, 0x4F, 5, 7, 8, 0x50],
                _ => &[0, 0, 0, 3, 0],
            };
            Some(vec![report(64, answer)])
        });
        let zones = Polychrome.open(&fake, &info()).unwrap().zones();
        let leds: Vec<_> = zones.iter().map(|z| z.leds).collect();
        assert_eq!((leds, &*zones[4].name), (vec![1, 1, 80, 79, 8], "Board"));
    }

    #[test]
    fn an_answer_meant_for_another_program_is_an_error() {
        let fake = Fake::new(|_, _| Some(vec![report(64, &[0, 0, 0, 7, 1, 1, 1, 1])]));
        assert!(Polychrome.open(&fake, &info()).is_err());
    }

    #[test]
    fn a_silent_board_is_an_error() {
        let silent = Fake::new(|_, _| Some(Vec::new()));
        assert!(Polychrome.open(&silent, &info()).is_err());
    }
}
