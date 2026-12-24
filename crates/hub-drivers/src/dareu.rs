//! DAREU EM901X, on its cable and through its receiver: battery and lights.
//! The battery is ported from Wireless-Device-Battery-Monitor (GPL-3.0), see
//! `docs/protocols/dareu.md`.
//!
//! The mouse keeps every change in its memory, so it only gets whole effects, never frames.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result, bail, ensure};
use hub_core::{BatteryReading, DeviceKind, Effect, HidInfo, Lighting, Link, Outcome};
use hub_core::{Rgb, Supported, Zone};
use hub_transport::{HidDevice, HidTransport};

use crate::light::{Light, LightDriver};
use crate::query::{drain, ms, no_answer, wait_for};
use crate::{Driver, Found};

const VID: u16 = 0x260D;
const CABLE: u16 = 0x1090;
const RECEIVER: u16 = 0x1074;
const REPORT_LEN: usize = 17;

const GET_BATTERY: u8 = 0x04;
const WRITE: u8 = 0x07;
const READ: u8 = 0x08;

/// Mode, red, green, blue, speed, brightness and a checksum.
type Settings = [u8; 7];
/// Where the mouse keeps them. Nothing else is ever written.
const LIGHTS: u8 = 0xA0;

const FLOWING: u8 = 0;
const OFF: u8 = 4;
/// Sent with `FLOWING`, which shows all colors. With pure green the mouse stayed green.
const FLOWING_COLOR: Rgb = Rgb(0x11, 0x00, 0xFF);

/// The steps of the official program, from slow to fast and from dim to bright. The first of
/// each pair is for `FLOWING`.
const SPEEDS: [[u8; 10]; 2] =
    [[10, 9, 8, 7, 6, 5, 4, 3, 2, 1], [255, 230, 210, 190, 170, 150, 130, 110, 70, 40]];
const BRIGHTNESS: [[u8; 10]; 2] = [
    [72, 92, 112, 132, 152, 172, 192, 212, 232, 252],
    [45, 50, 75, 100, 125, 150, 175, 200, 225, 255],
];

/// The collection with the answers, by the path of the one that takes commands.
static ANSWERS: Mutex<BTreeMap<String, HidInfo>> = Mutex::new(BTreeMap::new());
/// The mouse told a real level since its cable was connected.
static MEASURED: AtomicBool = AtomicBool::new(false);
/// Battery and lights take turns.
static TURN: Mutex<()> = Mutex::new(());

fn mode(effect: Effect) -> Option<u8> {
    Some(match effect {
        Effect::Rainbow => FLOWING,
        Effect::Breathing => 1,
        Effect::Static => 2,
        Effect::Off => OFF,
        Effect::Wave => 5,
        Effect::Gradient | Effect::Battery | Effect::Sparkle => return None,
    })
}

fn is_mouse(info: &HidInfo) -> bool {
    info.vid == VID && matches!(info.pid, CABLE | RECEIVER) && info.interface == 1
}

fn takes_commands(info: &HidInfo) -> bool {
    is_mouse(info)
        && (info.usage_page, info.usage) == (0xFF02, 2)
        && matches!(info.sizes.feature, 17 | 0)
}

fn answers(info: &HidInfo) -> bool {
    is_mouse(info)
        && (info.usage_page, info.usage) == (0xFF01, 0)
        && matches!(info.sizes.input, 17 | 0)
}

pub struct Dareu;

impl Driver for Dareu {
    fn matches(&self, info: &HidInfo, _: &[HidInfo]) -> bool {
        takes_commands(info)
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let input = present.iter().find(|i| answers(i) && i.same_interface(info));
        let input = input.context("the mouse has no collection for answers")?;
        let known = || ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
        known().insert(info.path.clone(), input.clone());

        let wired = info.pid == CABLE;
        // Without its mouse, the receiver goes on answering with the last level that it saw.
        let reading = if !wired && present.iter().any(|i| i.pid == CABLE && is_mouse(i)) {
            BatteryReading::missing(Outcome::Offline)
        } else {
            let reply = Mouse::open(transport, info, input)?.ask(GET_BATTERY, 0, &[])?;
            ensure!(reply[6] <= 100, "the mouse answered with an impossible level");
            let measured = wired && (MEASURED.load(Ordering::Relaxed) || reply[7] != 0);
            MEASURED.store(measured, Ordering::Relaxed);
            reading(wired, measured, reply[6], reply[7] != 0)
        };
        let link = if wired { Link::Usb } else { Link::Receiver };
        Ok(vec![Found {
            // As the borrowed driver called it before, so that it keeps its history.
            unit: Some("260d:1074:dareu:260D:1074".into()),
            ..Found::new("DAREU EM901X", DeviceKind::Mouse, link, reading)
        }])
    }
}

/// Two answers of the mouse are not true:
/// - Just connected to its cable, it says 100% and not charging, whatever its level is.
/// - Just without its cable, its receiver goes on saying that it charges.
fn reading(wired: bool, measured: bool, percent: u8, charging: bool) -> BatteryReading {
    match wired {
        true if !measured && percent == 100 => BatteryReading::missing(Outcome::Wired),
        true => BatteryReading::fresh(Some(percent), Some(charging)),
        false => BatteryReading::fresh(Some(percent), None),
    }
}

impl LightDriver for Dareu {
    fn matches(&self, info: &HidInfo) -> bool {
        let known = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
        takes_commands(info) && known.contains_key(&info.path)
    }

    fn effects(&self) -> Vec<Supported> {
        Supported::software().into_iter().filter(|s| mode(s.effect).is_some()).collect()
    }

    fn onboard(&self) -> bool {
        true
    }

    fn rivals(&self) -> &'static [(&'static str, &'static str)] {
        &[("OemDrv", "DAREU Driver")]
    }

    fn open(&self, transport: &dyn HidTransport, info: &HidInfo) -> Result<Box<dyn Light>> {
        let known = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
        let input = known.get(&info.path).context("the mouse was not asked yet")?;
        Ok(Box::new(Mouse::open(transport, info, input)?))
    }
}

struct Mouse {
    commands: Box<dyn HidDevice>,
    answers: Box<dyn HidDevice>,
}

impl Mouse {
    fn open(transport: &dyn HidTransport, commands: &HidInfo, answers: &HidInfo) -> Result<Self> {
        Ok(Self { commands: transport.open(commands)?, answers: transport.open(answers)? })
    }

    /// Reads `len` bytes, or writes `data` of that length.
    fn ask(&self, command: u8, len: u8, data: &[u8]) -> Result<Vec<u8>> {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let address = if len == 0 { 0 } else { LIGHTS };
        let mut request = [0; REPORT_LEN];
        request[..6].copy_from_slice(&[0x08, command, 0, 0, address, len]);
        request[6..6 + data.len()].copy_from_slice(data);
        request[16] = checksum(&request[..16]);
        drain(&*self.answers)?;
        self.commands.send_feature(&request)?;
        let fits = |reply: &[u8]| {
            reply.len() == REPORT_LEN
                && reply[..2] == [0x09, command]
                && (len == 0 || reply[3..6] == [0, address, len])
        };
        let reply = wait_for(&*self.answers, ms(1000), fits)?.ok_or_else(no_answer)?;
        ensure!(reply[2] == 0, "the mouse refused the command");
        Ok(reply)
    }

    fn settings(&self) -> Result<Settings> {
        let reply = self.ask(READ, 7, &[])?;
        let settings: Settings = reply[6..13].try_into()?;
        ensure!(settings[6] == checksum(&settings[..6]), "the lights of the mouse are not known");
        Ok(settings)
    }
}

impl Light for Mouse {
    fn zones(&self) -> Vec<Zone> {
        vec![Zone { name: "Mouse".into(), leds: 1 }]
    }

    fn apply(&self, lighting: &Lighting) -> Result<()> {
        // This also shows that the mouse is there and keeps its lights where we expect them.
        let before = self.settings()?;
        let after = settings(lighting, before)?;
        if after == before {
            return Ok(()); // spares its memory
        }
        self.ask(WRITE, 7, &after)?;
        ensure!(self.settings()? == after, "the mouse did not keep the change");
        Ok(())
    }
}

fn settings(lighting: &Lighting, before: Settings) -> Result<Settings> {
    let Some(mode) = mode(lighting.effect) else { bail!("the mouse does not have this effect") };
    let mut settings = before;
    // The dimmest step is not dark.
    if mode == OFF || lighting.brightness == 0 {
        settings[0] = OFF;
    } else {
        let table = usize::from(mode != FLOWING);
        let step = |percent: u8| (usize::from(percent.min(100)) * 9 + 50) / 100;
        let color = if mode == FLOWING { FLOWING_COLOR } else { lighting.color };
        let speed = SPEEDS[table][step(lighting.speed)];
        let brightness = BRIGHTNESS[table][step(lighting.brightness)];
        settings[..6].copy_from_slice(&[mode, color.0, color.1, color.2, speed, brightness]);
    }
    settings[6] = checksum(&settings[..6]);
    Ok(settings)
}

/// Everything with its checksum adds up to 55.
fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0x55, |rest: u8, b| rest.wrapping_sub(*b))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use crate::testing::hid;

    /// Read from a real mouse.
    const FLOWING_LIGHTS: Settings = [0x00, 0x11, 0x00, 0xFF, 0x05, 0xFC, 0x44];

    #[derive(Default)]
    struct State {
        lights: Settings,
        written: Vec<Settings>,
        queue: VecDeque<Vec<u8>>,
        /// Answers for the battery only, as a receiver without its mouse.
        alone: bool,
        deaf: bool,
    }

    /// Takes commands on one collection and answers on another.
    #[derive(Clone)]
    struct Fake(Rc<RefCell<State>>);

    struct Collection(Fake, HidInfo);

    impl HidTransport for Fake {
        fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
            unreachable!()
        }
        fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>> {
            Ok(Box::new(Collection(self.clone(), info.clone())))
        }
    }

    impl HidDevice for Collection {
        fn send_feature(&self, sent: &[u8]) -> Result<()> {
            assert!(takes_commands(&self.1));
            assert_eq!((sent.len(), sent[0], sent[16]), (17, 8, checksum(&sent[..16])));
            let state = &mut *self.0.0.borrow_mut();
            let mut reply = sent.to_vec();
            reply[0] = 9;
            match sent[1] {
                GET_BATTERY => reply[5..8].copy_from_slice(&[2, 95, 1]),
                _ if state.alone => return Ok(()),
                READ => reply[6..13].copy_from_slice(&state.lights),
                WRITE => {
                    let lights = sent[6..13].try_into().unwrap();
                    state.written.push(lights);
                    if !state.deaf {
                        state.lights = lights;
                    }
                }
                other => panic!("unexpected command {other:02X}"),
            }
            if sent[1] != GET_BATTERY {
                assert_eq!(sent[2..6], [0, 0, LIGHTS, 7]);
            }
            // An answer for another program comes first.
            state.queue.extend([vec![9; REPORT_LEN], reply]);
            Ok(())
        }
        fn get_feature(&self, _: &mut [u8]) -> Result<usize> {
            unreachable!()
        }
        fn read(&self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
            assert!(answers(&self.1));
            let Some(report) = self.0.0.borrow_mut().queue.pop_front() else {
                std::thread::sleep(timeout);
                return Ok(0);
            };
            buf[..report.len()].copy_from_slice(&report);
            Ok(report.len())
        }
    }

    fn fake() -> Fake {
        Fake(Rc::new(RefCell::new(State { lights: FLOWING_LIGHTS, ..Default::default() })))
    }

    fn collections(pid: u16, name: &str) -> [HidInfo; 2] {
        let at = |col, usage, sizes| HidInfo {
            interface: 1,
            path: format!(r"\\?\hid#{name}&mi_01&col0{col}#8&1&0&000{col}#{{4d1e}}"),
            ..hid(VID, pid, usage, sizes)
        };
        [at(5, (0xFF01, 0), (17, 0, 0)), at(6, (0xFF02, 2), (0, 0, 17))]
    }

    fn poll(fake: &Fake, info: &HidInfo, present: &[HidInfo]) -> Result<Found> {
        assert!(crate::driver_for(info, present).is_some());
        Ok(Driver::poll(&Dareu, fake, info, present)?.remove(0))
    }

    #[test]
    fn a_cable_and_its_receiver_are_one_mouse() {
        let (cable, receiver) = (collections(CABLE, "cable"), collections(RECEIVER, "receiver"));
        let both = [cable.clone(), receiver.clone()].concat();
        let fake = fake();
        let wired = poll(&fake, &cable[1], &both).unwrap();
        assert_eq!((wired.reading.percent, wired.reading.charging), (Some(95), Some(true)));
        let old = poll(&fake, &receiver[1], &both).unwrap();
        assert_eq!((old.reading.outcome, &old.unit), (Outcome::Offline, &wired.unit));
        let wireless = poll(&fake, &receiver[1], &receiver).unwrap();
        assert_eq!((wireless.reading.percent, wireless.link), (Some(95), Link::Receiver));
        assert_eq!(wireless.reading.charging, None, "that is from before");
        assert!(poll(&fake, &receiver[1], &receiver[1..]).is_err(), "nowhere to answer");
    }

    #[test]
    fn does_not_believe_the_first_level_on_the_cable() {
        assert_eq!(reading(true, false, 100, false), BatteryReading::missing(Outcome::Wired));
        assert_eq!(reading(true, true, 80, true), BatteryReading::fresh(Some(80), Some(true)));
        assert_eq!(reading(true, true, 100, false).percent, Some(100), "it was charging before");
    }

    fn light(fake: &Fake, name: &str) -> Box<dyn Light> {
        let mouse = collections(CABLE, name);
        assert!(!LightDriver::matches(&Dareu, &mouse[1]), "not known yet");
        poll(fake, &mouse[1], &mouse).unwrap();
        assert!(LightDriver::matches(&Dareu, &mouse[1]));
        LightDriver::open(&Dareu, fake, &mouse[1]).unwrap()
    }

    const GREEN: Lighting = Lighting {
        effect: Effect::Static,
        color: Rgb(0, 0xFF, 0),
        brightness: 100,
        speed: 0,
        direction: hub_core::Direction::Right,
    };

    #[test]
    fn writes_once_and_checks_the_result() {
        let fake = fake();
        let light = light(&fake, "writes");
        light.apply(&GREEN).unwrap();
        light.apply(&GREEN).unwrap();
        assert_eq!(fake.0.borrow().written, [[2, 0, 0xFF, 0, 0xFF, 0xFF, 0x56]]);
        fake.0.borrow_mut().deaf = true;
        assert!(light.apply(&Lighting { color: Rgb(1, 2, 3), ..GREEN }).is_err());
        assert_eq!(fake.0.borrow().written.len(), 2, "never tried again by itself");
    }

    #[test]
    fn writes_nothing_to_a_mouse_that_is_away_or_different() {
        let fake = fake();
        let light = light(&fake, "away");
        fake.0.borrow_mut().alone = true;
        assert!(light.apply(&GREEN).is_err());
        *fake.0.borrow_mut() = State { lights: [0xFF; 7], ..Default::default() };
        assert!(light.apply(&GREEN).is_err());
        assert!(fake.0.borrow().written.is_empty());
    }

    #[test]
    fn uses_the_steps_of_the_official_program() {
        let sent = |effect, brightness, speed| {
            settings(&Lighting { effect, brightness, speed, ..GREEN }, FLOWING_LIGHTS)
        };
        assert_eq!(sent(Effect::Rainbow, 100, 55).unwrap(), FLOWING_LIGHTS, "not in green");
        assert_eq!(sent(Effect::Breathing, 1, 100).unwrap()[..6], [1, 0, 0xFF, 0, 40, 45]);
        let dark = [4, 0x11, 0x00, 0xFF, 0x05, 0xFC, 0x40];
        assert_eq!(sent(Effect::Off, 100, 0).unwrap(), dark);
        assert_eq!(sent(Effect::Static, 0, 0).unwrap(), dark);
        assert!(sent(Effect::Sparkle, 100, 0).is_err());
    }
}
