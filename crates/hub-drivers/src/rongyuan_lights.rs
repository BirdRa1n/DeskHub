//! Lights of the Rongyuan keyboards, on their cable and through their receiver.
//! Ported from OpenRGB (GPL-2.0-or-later) and sharkfin (GPL-3.0), see
//! `docs/protocols/rongyuan.md`.
//!
//! These keyboards keep every change, so they only get whole effects, never frames.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use hub_core::{Direction, Effect, HidInfo, Lighting, Rgb, Supported, Zone};
use hub_transport::{HidDevice, HidTransport};

use crate::boards::{Board, BoardLights, Directions, board};
use crate::light::{Light, LightDriver};
use crate::rongyuan::{self, Slot};

const SET_LIGHTS: u8 = 0x07;
const GET_LIGHTS: u8 = 0x87;
const WAVE: u8 = 0x04;

/// Every keyboard of the family has these.
fn mode(effect: Effect) -> Option<u8> {
    Some(match effect {
        Effect::Off => 0x00,
        Effect::Static => 0x01,
        Effect::Breathing => 0x02,
        Effect::Wave | Effect::Rainbow => WAVE,
        Effect::Sparkle => 0x06,
        Effect::Gradient | Effect::Battery => return None,
    })
}

pub struct Rongyuan;

impl LightDriver for Rongyuan {
    fn matches(&self, info: &HidInfo) -> bool {
        // The battery driver asked for the model. It is asked again before every change.
        (rongyuan::is_receiver(info) || rongyuan::is_keyboard(info))
            && rongyuan::keyboard_at(&info.path).is_some_and(|b| b.lights.is_some())
    }

    fn effects(&self) -> Vec<Supported> {
        Supported::software().into_iter().filter(|s| mode(s.effect).is_some()).collect()
    }

    fn onboard(&self) -> bool {
        true
    }

    fn open(&self, transport: &dyn HidTransport, info: &HidInfo) -> Result<Box<dyn Light>> {
        Ok(Box::new(Keyboard { device: transport.open(info)?, info: info.clone() }))
    }
}

struct Keyboard {
    device: Box<dyn HidDevice>,
    info: HidInfo,
}

impl Light for Keyboard {
    fn zones(&self) -> Vec<Zone> {
        // The effects color each key, but the protocol only takes one color for all.
        vec![Zone { name: "Keys".into(), leds: 1 }]
    }

    fn apply(&self, lighting: &Lighting) -> Result<()> {
        let _turn = rongyuan::turn();
        let device = &*self.device;
        let wireless = rongyuan::is_receiver(&self.info);
        let board = if wireless {
            board(rongyuan::identify(device, Slot::Keyboard)?)
        } else {
            rongyuan::identify_on_cable(device, &self.info)?
        };
        let Board { name, lights, .. } = board.context("an unknown keyboard is connected")?;
        let lights = lights.with_context(|| format!("the lights of the {name} are not known"))?;
        let report = report(lighting, lights)?;
        if !wireless {
            return device.send_feature(&report);
        }
        rongyuan::relay(device, Slot::Keyboard, &report[1..10])?;
        sleep(Duration::from_millis(100));
        // The receiver takes the change even if the keyboard never gets it.
        let now = rongyuan::relay_query(device, Slot::Keyboard, GET_LIGHTS)?;
        let (mode, brightness, option) = (2, 4, 5);
        let kept = [mode, brightness, option].iter().all(|&at| now[at] == report[at]);
        ensure!(kept, "the keyboard did not keep the change");
        Ok(())
    }
}

fn report(lighting: &Lighting, board: BoardLights) -> Result<[u8; 65]> {
    let mode = mode(lighting.effect).context("the keyboard does not have this effect")?;
    let option = match lighting.effect {
        Effect::Rainbow => board.rainbow,
        _ => board.one_color(),
    };
    // Step 0 is dark, so it is only for 0%.
    let brightness = match lighting.effect {
        Effect::Off => 0,
        _ => {
            let steps = u16::from(board.brightness_steps);
            (u16::from(lighting.brightness.min(100)) * steps).div_ceil(100) as u8
        }
    };
    // Five speeds. It is the time between two steps of the effect.
    let speed = board.slowest - ((u16::from(lighting.speed.min(100)) * 4 + 50) / 100) as u8;
    // Their own programs never send pure white either.
    let color = match lighting.color {
        Rgb(0xFF, 0xFF, 0xFF) => Rgb(0xFA, 0xFA, 0xFA),
        color => color,
    };
    let direction = match (lighting.direction, board.directions) {
        _ if mode != WAVE => 0x00,
        (_, Directions::None) => 0x00,
        (Direction::Up, _) => 0x30,
        (Direction::Down, _) | (_, Directions::Vertical) => 0x20,
        (Direction::Right, _) => 0x00,
        (Direction::Left, _) => 0x10,
    };
    let mut report = [0; 65];
    let values =
        [SET_LIGHTS, mode, speed, brightness, option | direction, color.0, color.1, color.2];
    report[1..9].copy_from_slice(&values);
    // OpenRGB subtracts from the next power of two instead. That is only the same from a sum of
    // 129 on, and the K86 drops the others.
    report[9] = !values.iter().fold(0, |sum: u8, v| sum.wrapping_add(*v));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use hub_core::{Link, Outcome};

    use super::*;
    use crate::testing::{Fake, hid};

    fn lights(model: u32) -> BoardLights {
        board(model).unwrap().lights.unwrap()
    }

    fn at(path: &str, pid: u16) -> HidInfo {
        HidInfo { interface: 2, path: path.into(), ..hid(0x3151, pid, (0xFFFF, 2), (0, 0, 65)) }
    }

    #[test]
    fn builds_the_report_of_an_effect() {
        let sent = |effect, color, brightness, speed| {
            let lighting = Lighting { effect, color, brightness, speed, ..Default::default() };
            report(&lighting, lights(1168)).unwrap()[1..10].to_vec()
        };
        let gray = Rgb(0xB4, 0xB4, 0xB4);
        assert_eq!(sent(Effect::Breathing, gray, 100, 80), [7, 2, 2, 4, 7, 0xB4, 0xB4, 0xB4, 0xCD]);
        assert_eq!(sent(Effect::Off, Rgb(0, 0, 0), 100, 0), [7, 0, 5, 0, 7, 0, 0, 0, 0xEC]);
        assert_eq!(sent(Effect::Static, gray, 1, 0)[3], 1, "dim is not dark");
        assert_eq!(sent(Effect::Static, gray, 0, 0)[3], 0);
        assert_eq!(sent(Effect::Rainbow, gray, 50, 100)[1..5], [4, 1, 2, 8]);
        for (effect, direction, option) in [
            (Effect::Wave, Direction::Left, 0x17),
            (Effect::Rainbow, Direction::Up, 0x38),
            (Effect::Static, Direction::Up, 7),
        ] {
            let lighting = Lighting { effect, direction, ..Default::default() };
            assert_eq!(report(&lighting, lights(1168)).unwrap()[5], option);
        }
        let battery = Lighting { effect: Effect::Battery, ..Default::default() };
        assert!(report(&battery, lights(1168)).is_err());
    }

    #[test]
    fn follows_the_differences_between_models() {
        let sent = |model, effect, speed| {
            let lighting = Lighting { effect, speed, ..Default::default() };
            report(&lighting, lights(model)).unwrap()
        };
        // Speeds from 4 to 0 instead of 5 to 1, and swapped options.
        let x65 = |effect, speed| sent(2268, effect, speed);
        assert_eq!((x65(Effect::Wave, 0)[3], x65(Effect::Wave, 100)[3]), (4, 0));
        assert_eq!((x65(Effect::Static, 0)[5], x65(Effect::Rainbow, 0)[5]), (8, 7));
        let vertical = BoardLights { directions: Directions::Vertical, ..lights(2268) };
        let wave = Lighting { effect: Effect::Wave, ..Default::default() };
        assert_eq!(report(&wave, vertical).unwrap()[5], 0x28);
    }

    type Written = Rc<RefCell<Vec<Vec<u8>>>>;

    /// A keyboard on its cable, or behind a receiver that answers as in captures from hardware.
    fn keyboard(wireless: bool, model: u32, deaf: bool) -> (Fake, Written) {
        let written = Written::default();
        let log = written.clone();
        let asked = Cell::new(0);
        let routed = Cell::new(false);
        let lights = RefCell::new(vec![4, 2, 4, 8, 0xFF, 0xFF, 0xFF]);
        let answer = move |query: u8, lights: &[u8]| {
            let mut reply = vec![0; 65];
            reply[1] = query;
            match query {
                0x8F => reply[2..6].copy_from_slice(&model.to_le_bytes()),
                0x87 => reply[2..9].copy_from_slice(lights),
                _ => panic!("nothing was asked"),
            }
            reply
        };
        let fake = Fake::new(move |_, sent| match sent[1] {
            0xF7 if wireless => {
                let mut reply = vec![0; 65];
                let waiting = u8::from(asked.get() != 0);
                reply[1..8].copy_from_slice(&[waiting, 0x60, 0, 0, 1, 1, 1]);
                Some(vec![reply])
            }
            0xF6 if wireless => {
                assert_eq!(sent[2], 0x0A);
                routed.set(true);
                Some(vec![])
            }
            0xFC if wireless => Some(vec![answer(asked.replace(0), &lights.borrow())]),
            query @ (0x8F | 0x87) => {
                assert_eq!(sent[8], !query);
                if !wireless {
                    return Some(vec![answer(query, &lights.borrow())]);
                }
                assert!(routed.get());
                asked.set(query);
                Some(vec![])
            }
            SET_LIGHTS => {
                log.borrow_mut().push(sent[1..10].to_vec());
                if !deaf {
                    *lights.borrow_mut() = sent[2..9].to_vec();
                }
                Some(vec![])
            }
            other => panic!("unexpected command {other:02X}"),
        });
        (fake, written)
    }

    const BLUE: Lighting = Lighting {
        effect: Effect::Static,
        color: Rgb(0, 0, 0xFF),
        brightness: 100,
        speed: 40,
        direction: Direction::Right,
    };

    fn apply(fake: &Fake, info: &HidInfo) -> Result<()> {
        Rongyuan.open(fake, info).unwrap().apply(&BLUE)
    }

    #[test]
    fn writes_through_the_receiver_as_the_model_needs_and_checks_the_result() {
        for (model, unit, name) in
            [(1168, "3151:4015", "Attack Shark K86"), (2268, "rongyuan:2268", "Attack Shark X65HE")]
        {
            let info = at(&format!("receiver {model}"), 0x4011);
            let (fake, written) = keyboard(true, model, false);
            assert!(!Rongyuan.matches(&info), "not known yet");
            let found = fake.poll(std::slice::from_ref(&info)).unwrap().remove(0);
            assert_eq!((found.unit.as_deref(), found.name.as_deref()), (Some(unit), Some(name)));
            assert_eq!(found.reading.percent, Some(96));
            assert!(Rongyuan.matches(&info));
            apply(&fake, &info).unwrap();
            assert_eq!(*written.borrow(), [report(&BLUE, lights(model)).unwrap()[1..10].to_vec()]);
        }
        let info = at("receiver", 0x4011);
        for model in [606, 0x00FF_0001] {
            let (unknown, written) = keyboard(true, model, false);
            unknown.poll(std::slice::from_ref(&info)).unwrap();
            assert!(!Rongyuan.matches(&info));
            assert!(apply(&unknown, &info).is_err() && written.borrow().is_empty());
        }
        let (deaf, _) = keyboard(true, 1168, true);
        assert!(apply(&deaf, &info).is_err());
    }

    #[test]
    fn a_keyboard_on_its_cable_says_what_it_is() {
        let info = at("cable", 0x4015);
        // The K86 has this one too, and it takes no commands.
        let deaf = HidInfo { interface: 1, ..hid(0x3151, 0x4015, (0xFFFF, 1), (4, 0, 0)) };
        let (akko, written) = keyboard(false, 1042, false);
        assert!(akko.poll(std::slice::from_ref(&deaf)).is_err());
        let found = akko.poll(&[deaf, info.clone()]).unwrap().remove(0);
        assert_eq!((found.name.as_deref(), found.link), (Some("Akko 5075B Plus"), Link::Usb));
        assert_eq!(found.reading.outcome, Outcome::Wired);
        apply(&akko, &info).unwrap();
        assert_eq!(written.borrow()[0][4], 8, "its options are swapped");

        let (new, written) = keyboard(false, 999_999, false);
        assert!(new.poll(std::slice::from_ref(&info)).unwrap().is_empty());
        assert!(!Rongyuan.matches(&info));
        assert!(apply(&new, &info).is_err() && written.borrow().is_empty());
    }

    #[test]
    fn checksum_holds_for_dark_and_bright_colors() {
        let checksum = |color| {
            let lighting = Lighting { color, ..Default::default() };
            report(&lighting, lights(1168)).unwrap()[9]
        };
        let rest = 0xFF - checksum(Rgb(0, 0, 0));
        assert_eq!(checksum(Rgb(0, 0, 0x40)), 0xFF - rest - 0x40);
        assert_eq!(checksum(Rgb(0, 0, 0u8.wrapping_sub(rest))), 0xFF, "the sum is 256");
    }
}
