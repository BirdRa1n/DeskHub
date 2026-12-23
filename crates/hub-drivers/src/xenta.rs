//! Xenta mice (Attack Shark, Delux and others), on their 2.4 GHz receivers and on their cables.
//! Listen only: nothing is ever sent.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/xenta.md`.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::{Driver, Found};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub model: u8,
    pub state: u8,
    pub level: u8,
}

/// Products that only exist as the cable of a mouse.
const CABLES: [u16; 4] = [0xFA55, 0x2155, 0x2015, 0x212C];

/// By the path of the collection: the model that was last heard there.
static HEARD: Mutex<BTreeMap<String, u8>> = Mutex::new(BTreeMap::new());

fn heard() -> MutexGuard<'static, BTreeMap<String, u8>> {
    HEARD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Joins the cable and the receiver of a mouse. Two of the same model count as one.
fn unit(model: u8) -> String {
    format!("xenta:{model:02x}")
}

pub struct Xenta;

impl Driver for Xenta {
    fn matches(&self, info: &HidInfo, _: &[HidInfo]) -> bool {
        info.vid == 0x1D57
            && info.usage_page == 0x000A
            && (matches!(info.pid, 0xFA60 | 0xFA61) || CABLES.contains(&info.pid))
    }

    fn listens(&self) -> bool {
        true
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        // Frames come about every 2 s and two are needed.
        let device = transport.open(info)?;
        let (frame, reading) = read(&*device, info.pid, Duration::from_secs(8))?;
        let on_cable = CABLES.contains(&info.pid)
            || reading.outcome == Outcome::Wired
            || reading.charging == Some(true);
        // A silent cable is still a cable.
        let silent_cable = frame.is_none() && CABLES.contains(&info.pid);
        let reading = if silent_cable { BatteryReading::missing(Outcome::Wired) } else { reading };
        // Model 0 is shared by different mice.
        let model = frame.map(|f| f.model).filter(|m| *m != 0);
        let mut heard = heard();
        heard.retain(|path, _| present.iter().any(|i| i.path == *path));
        // A mouse on its cable leaves its receiver silent.
        let guess = heard.iter().find(|(path, _)| **path != info.path).map(|(_, model)| *model);
        if let Some(model) = model {
            heard.insert(info.path.clone(), model);
        }
        Ok(vec![Found {
            slot: "mouse".into(),
            unit: model.map(unit),
            name: frame.and_then(Frame::model_name).map(Into::into),
            // Without a guess, the product itself is listed.
            kind: if silent_cable && guess.is_none() {
                DeviceKind::Other
            } else {
                DeviceKind::Mouse
            },
            link: if on_cable { Link::Usb } else { Link::Receiver },
            reading,
            guess: guess.filter(|_| frame.is_none()).map(unit),
            coarse: frame.is_some_and(Frame::in_tens),
        }])
    }
}

pub fn parse(bytes: &[u8]) -> Option<Frame> {
    match *bytes {
        [0x03, model, 0x40 | 0x41, state, level, ..] => Some(Frame { model, state, level }),
        _ => None,
    }
}

impl Frame {
    pub fn model_name(self) -> Option<&'static str> {
        Some(match self.model {
            0x02 => "Attack Shark X8 SE",
            0x06 => "Attack Shark X8 Plus",
            0x07 => "Attack Shark X11 SE",
            0x08 => "Attack Shark X8 Pro",
            0x0E => "Attack Shark G3 Pro",
            0x10 => "Attack Shark X6 / R1",
            0x24 => "Attack Shark V6",
            0x30 | 0x3D | 0x50 => "Delux M900 Pro",
            0x47 => "IO Nova SE",
            0x4E => "Attack Shark X3 Max",
            0x55 => "Attack Shark X11",
            0xBE => "Attack Shark X11 Pro",
            0xE5 => "Attack Shark V3 Pro",
            _ => return None,
        })
    }

    /// The level is sent as 0 to 10.
    fn in_tens(self) -> bool {
        matches!(self.model, 0x10 | 0xB3)
    }

    pub fn reading(self, pid: u16) -> BatteryReading {
        match self.state {
            // The level is frozen while it charges, except for the one that sends its own.
            2 | 3 if pid == 0x2015 && (1..=100).contains(&self.level) => {
                return BatteryReading::fresh(Some(self.level), Some(true));
            }
            // Full. On the cable products this state is not known to mean that.
            2 if !CABLES.contains(&pid) => return BatteryReading::fresh(Some(100), Some(true)),
            2 | 3 => return BatteryReading::missing(Outcome::Wired),
            _ if CABLES.contains(&pid) => return BatteryReading::missing(Outcome::Wired),
            _ => {}
        }
        let percent = if self.model == 0x00 {
            // ARDOR Fury V2 encodes charge tiers instead of a percentage; not ported yet.
            None
        } else if self.in_tens() {
            self.level.checked_mul(10)
        } else {
            Some(self.level)
        };
        BatteryReading::fresh(percent.filter(|p| *p <= 100), Some(false))
    }
}

/// Waits for two equal frames: every link-up starts with a false 100%.
/// Silence means asleep, since an awake mouse makes the receiver broadcast.
pub fn read(
    device: &dyn HidDevice,
    pid: u16,
    timeout: Duration,
) -> Result<(Option<Frame>, BatteryReading)> {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    let mut buf = [0u8; 64];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok((None, BatteryReading::missing(Outcome::Asleep)));
        }
        let len = device.read(&mut buf, left)?;
        let Some(frame) = parse(&buf[..len]) else { continue };
        if last == Some(frame) {
            return Ok((Some(frame), frame.reading(pid)));
        }
        last = Some(frame);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use anyhow::bail;

    use super::*;

    #[test]
    fn parses_captured_frames() {
        let frame = parse(&[0x03, 0x50, 0x41, 0x01, 0x45]).unwrap();
        assert_eq!(frame, Frame { model: 0x50, state: 1, level: 69 });
        assert_eq!(frame.reading(0xFA60), BatteryReading::fresh(Some(69), Some(false)));

        let charging = parse(&[0x03, 0x0E, 0x40, 0x03, 0x51]).unwrap();
        assert_eq!(charging.model_name(), Some("Attack Shark G3 Pro"));
        let wired = BatteryReading::missing(Outcome::Wired);
        assert_eq!(charging.reading(0x212C), wired, "its level is frozen");
        let full = Frame { state: 2, ..frame };
        assert_eq!(full.reading(0xFA61), BatteryReading::fresh(Some(100), Some(true)));
        assert_eq!(full.reading(0xFA55), wired);
    }

    #[test]
    fn rejects_other_reports() {
        assert_eq!(parse(&[0x02, 0x50, 0x41, 0x01, 0x45]), None);
        assert_eq!(parse(&[0x03, 0x50, 0x01, 0x01, 0x45]), None);
        assert_eq!(parse(&[0x03, 0x50, 0x41, 0x01]), None);
    }

    #[test]
    fn never_invents_a_level() {
        let level = |model, level| Frame { model, state: 1, level }.reading(0xFA60).percent;
        assert_eq!(level(0x10, 7), Some(70));
        assert_eq!(level(0x10, 200), None);
        assert_eq!(level(0x55, 101), None);
        assert_eq!(level(0x00, 50), None);
    }

    struct Frames(RefCell<Vec<[u8; 5]>>);

    impl HidDevice for Frames {
        fn send_feature(&self, _: &[u8]) -> Result<()> {
            bail!("the driver must only listen")
        }
        fn get_feature(&self, _: &mut [u8]) -> Result<usize> {
            bail!("the driver must only listen")
        }
        fn read(&self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
            let Some(frame) = self.0.borrow_mut().pop() else {
                std::thread::sleep(timeout);
                return Ok(0);
            };
            buf[..5].copy_from_slice(&frame);
            Ok(5)
        }
    }

    #[test]
    fn skips_the_false_first_level() {
        let real = [0x03, 0x55, 0x40, 0x01, 42];
        let device = Frames(RefCell::new(vec![real, real, [0x03, 0x55, 0x40, 0x01, 100]]));
        let (_, reading) = read(&device, 0xFA60, Duration::from_secs(1)).unwrap();
        assert_eq!(reading.percent, Some(42));
    }

    #[test]
    fn silence_is_asleep() {
        let device = Frames(RefCell::new(vec![[0x03, 0x55, 0x40, 0x01, 100]]));
        let (_, reading) = read(&device, 0xFA60, Duration::from_millis(10)).unwrap();
        assert_eq!(reading.outcome, Outcome::Asleep);
    }

    /// Answers with the frames of the collection's path: "<model> <state> <level>", or silence.
    struct Mice;

    impl HidTransport for Mice {
        fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
            unreachable!()
        }
        fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>> {
            let numbers: Vec<u8> = info.product.split(' ').filter_map(|n| n.parse().ok()).collect();
            let [model, state, level] = numbers[..] else { bail!("nothing to read") };
            let frame = [0x03, model, 0x40, state, level];
            Ok(Box::new(Frames(RefCell::new(vec![frame, frame]))))
        }
    }

    #[test]
    fn the_cable_and_the_receiver_name_the_same_mouse() {
        let info = |path: &str, pid, frame: &str| HidInfo {
            path: path.into(),
            vid: 0x1D57,
            pid,
            usage_page: 0x000A,
            product: frame.into(),
            ..Default::default()
        };
        let present = [info("same-a", 0xFA60, "16 1 7"), info("same-b", 0xFA61, "16 3 7")];
        let poll = |i: usize| Xenta.poll(&Mice, &present[i], &present).unwrap().remove(0);
        assert!(present.iter().all(|i| Xenta.matches(i, &present)));
        let (wireless, wired) = (poll(0), poll(1));
        assert_eq!((wireless.reading.percent, wireless.link), (Some(70), Link::Receiver));
        assert_eq!((wired.reading.outcome, wired.link), (Outcome::Wired, Link::Usb));
        assert_eq!(wireless.unit, wired.unit);
    }
}
