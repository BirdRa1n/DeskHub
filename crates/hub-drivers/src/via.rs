//! Lights of keyboards with VIA, the open protocol of QMK keyboards and their web configurators.
//! Written from the protocol in QMK (GPL-2.0-or-later), see `docs/protocols/via.md`.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result, bail, ensure};
use hub_core::{BatteryReading, Bus, DeviceKind, Effect, HidInfo, Lighting, Link, Outcome};
use hub_core::{Supported, Zone};
use hub_transport::{HidDevice, HidTransport};

use crate::catalog::is_bootloader;
use crate::light::{Light, LightDriver};
use crate::query::{is_first, ms, no_answer, query};
use crate::{Driver, Found};

const REPORT_LEN: usize = 33;

const GET_VERSION: u8 = 0x01;
const SET_VALUE: u8 = 0x07;
const GET_VALUE: u8 = 0x08;
const SAVE: u8 = 0x09;
/// The first version with channels.
const CHANNELS: u16 = 0x000C;

const BRIGHTNESS: u8 = 1;
const EFFECT: u8 = 2;
const COLOR: u8 = 4;
/// The other effects have different numbers on each keyboard.
const ONE_COLOR: u8 = 1;

/// Lights under each key, then lights around the case.
const RGB_CHANNELS: [u8; 2] = [3, 2];

/// The channel of the lights, by the path of the collection.
static CHANNEL: Mutex<BTreeMap<String, u8>> = Mutex::new(BTreeMap::new());

/// Receivers use the same collection for protocols of their own. A few vendors do on all products.
fn is_via(info: &HidInfo) -> bool {
    let product = info.product.to_lowercase();
    (info.usage_page, info.usage) == (0xFF60, 0x0061)
        && info.bus == Bus::Usb
        && matches!((info.sizes.input, info.sizes.output), (33, 33) | (0, 0))
        && !matches!(info.vid, 0x0C45 | 0x106C | 0x342D | 0x391D)
        && !["2.4g", "receiver", "dongle", "link"].iter().any(|word| product.contains(word))
        && !product.trim().is_empty()
        && !is_bootloader(&product)
}

pub struct Via;

impl Driver for Via {
    fn matches(&self, info: &HidInfo, present: &[HidInfo]) -> bool {
        is_via(info) && is_first(info, present, is_via)
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        _: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let channel = || CHANNEL.lock().unwrap_or_else(PoisonError::into_inner);
        if !channel().contains_key(&info.path) {
            let device = transport.open(info)?;
            let version = ask(&*device, &[GET_VERSION])?;
            ensure!(u16::from_be_bytes([version[1], version[2]]) >= CHANNELS, "an older VIA");
            let found = RGB_CHANNELS.into_iter().find(|&c| get(&*device, c, EFFECT).is_ok());
            // 0: no lights that can be colored.
            channel().insert(info.path.clone(), found.unwrap_or(0));
        }
        let wired = BatteryReading::missing(Outcome::Wired);
        Ok(vec![Found {
            unit: Some(format!("{:04x}:{:04x}", info.vid, info.pid)),
            ..Found::new(info.product.trim(), DeviceKind::Keyboard, Link::Usb, wired)
        }])
    }

    fn reads_battery(&self) -> bool {
        false
    }
}

/// Answers repeat the command, or start with FF.
fn ask(device: &dyn HidDevice, command: &[u8]) -> Result<Vec<u8>> {
    let mut request = [0; REPORT_LEN];
    request[1..=command.len()].copy_from_slice(command);
    let answers = |reply: &[u8]| {
        reply.len() == REPORT_LEN - 1
            && matches!(reply[0], first if first == command[0] || first == 0xFF)
    };
    let reply = query(device, &request, ms(500), answers)?.ok_or_else(no_answer)?;
    ensure!(reply[0] == command[0], "the keyboard does not know this command");
    Ok(reply)
}

fn get(device: &dyn HidDevice, channel: u8, value: u8) -> Result<u8> {
    Ok(ask(device, &[GET_VALUE, channel, value])?[3])
}

impl LightDriver for Via {
    fn matches(&self, info: &HidInfo) -> bool {
        let channels = CHANNEL.lock().unwrap_or_else(PoisonError::into_inner);
        is_via(info) && channels.get(&info.path).is_some_and(|channel| *channel != 0)
    }

    fn effects(&self) -> Vec<Supported> {
        let effects = Supported::software().into_iter();
        effects.filter(|s| matches!(s.effect, Effect::Static | Effect::Off)).collect()
    }

    fn onboard(&self) -> bool {
        true
    }

    fn rivals(&self) -> &'static [(&'static str, &'static str)] {
        &[("via", "VIA"), ("vial", "Vial")]
    }

    fn open(&self, transport: &dyn HidTransport, info: &HidInfo) -> Result<Box<dyn Light>> {
        let channels = CHANNEL.lock().unwrap_or_else(PoisonError::into_inner);
        let channel = *channels.get(&info.path).context("the keyboard was not asked yet")?;
        Ok(Box::new(Lights { device: transport.open(info)?, channel }))
    }
}

struct Lights {
    device: Box<dyn HidDevice>,
    channel: u8,
}

impl Light for Lights {
    fn zones(&self) -> Vec<Zone> {
        vec![Zone { name: "Keys".into(), leds: 1 }]
    }

    fn apply(&self, lighting: &Lighting) -> Result<()> {
        let device = &*self.device;
        let set = |value, data: &[u8]| {
            ask(device, &[&[SET_VALUE, self.channel, value], data].concat()).map(drop)
        };
        let effect = match lighting.effect {
            Effect::Off => 0,
            Effect::Static => ONE_COLOR,
            _ => bail!("the keyboard does not have this effect"),
        };
        if effect == ONE_COLOR {
            let (hue, saturation, value) = hsv(lighting);
            set(COLOR, &[hue, saturation])?;
            set(BRIGHTNESS, &[value])?;
        }
        set(EFFECT, &[effect])?;
        ensure!(get(device, self.channel, EFFECT)? == effect, "the keyboard did not change");
        ask(device, &[SAVE, self.channel]).map(drop)
    }
}

fn hsv(lighting: &Lighting) -> (u8, u8, u8) {
    let color = lighting.color;
    let max = color.0.max(color.1).max(color.2);
    let min = color.0.min(color.1).min(color.2);
    let saturation = u16::from(max - min) * 255 / u16::from(max.max(1));
    let value = u16::from(max) * u16::from(lighting.brightness.min(100)) / 100;
    ((color.hue() * 256.0).round() as u16 as u8, saturation as u8, value as u8)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use hub_core::Rgb;

    use super::*;
    use crate::testing::{Fake, hid, report};

    type Values = Rc<RefCell<BTreeMap<(u8, u8), Vec<u8>>>>;

    fn keyboard(path: &str) -> HidInfo {
        HidInfo {
            path: path.into(),
            product: "Q1 Pro".into(),
            ..hid(0x3434, 0x0610, (0xFF60, 0x61), (33, 33, 0))
        }
    }

    fn fake(version: u8, channel: Option<u8>) -> (Fake, Values) {
        let values = Values::default();
        let kept = values.clone();
        let fake = Fake::new(move |_, sent| {
            assert_eq!((sent.len(), sent[0]), (REPORT_LEN, 0));
            let mut reply = sent[1..].to_vec();
            match sent[1] {
                GET_VERSION => reply[2] = version,
                _ if Some(sent[2]) != channel => reply[0] = 0xFF,
                SET_VALUE => {
                    kept.borrow_mut().insert((SET_VALUE, sent[3]), sent[4..6].to_vec());
                }
                GET_VALUE => {
                    let value = kept.borrow().get(&(SET_VALUE, sent[3])).map_or(9, |v| v[0]);
                    reply[3] = value;
                }
                SAVE => {
                    kept.borrow_mut().insert((SAVE, 0), vec![]);
                }
                other => panic!("unexpected command {other:02X}"),
            }
            // Something for another program comes first.
            Some(vec![report(32, &[0x55]), reply])
        });
        (fake, values)
    }

    #[test]
    fn sets_one_color_and_saves_it() {
        let info = keyboard("lit");
        let (fake, values) = fake(12, Some(3));
        let found = fake.poll(std::slice::from_ref(&info)).unwrap().remove(0);
        assert_eq!(
            (found.name.as_deref(), found.reading.outcome),
            (Some("Q1 Pro"), Outcome::Wired)
        );
        assert!(LightDriver::matches(&Via, &info));
        let light = LightDriver::open(&Via, &fake, &info).unwrap();
        let color = Rgb(0, 0, 0xFF);
        light.apply(&Lighting { color, brightness: 50, ..Default::default() }).unwrap();
        let get = |command, value| values.borrow().get(&(command, value)).cloned();
        assert_eq!(get(SET_VALUE, COLOR), Some(vec![171, 255]));
        assert_eq!(get(SET_VALUE, BRIGHTNESS).unwrap()[0], 127);
        assert_eq!(get(SET_VALUE, EFFECT).unwrap()[0], ONE_COLOR);
        assert!(get(SAVE, 0).is_some());
        light.apply(&Lighting { effect: Effect::Off, ..Default::default() }).unwrap();
        assert_eq!(get(SET_VALUE, EFFECT).unwrap()[0], 0);
        assert!(light.apply(&Lighting { effect: Effect::Wave, ..Default::default() }).is_err());
    }

    #[test]
    fn a_keyboard_without_colors_or_with_an_old_version_has_no_lights() {
        let dark = keyboard("dark");
        assert_eq!(fake(12, None).0.poll(std::slice::from_ref(&dark)).unwrap().len(), 1);
        assert!(!LightDriver::matches(&Via, &dark));
        let old = keyboard("old");
        assert!(fake(11, Some(3)).0.poll(std::slice::from_ref(&old)).is_err());
        assert!(!LightDriver::matches(&Via, &old));
    }

    #[test]
    fn leaves_receivers_and_bootloaders_alone() {
        for product in ["2.4G Receiver", "Keychron Link", "", "STM32 BOOTLOADER"] {
            assert!(!is_via(&HidInfo { product: product.into(), ..keyboard("x") }), "{product}");
        }
        assert!(!is_via(&HidInfo { vid: 0x0C45, ..keyboard("x") }));
    }
}
