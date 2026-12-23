//! Xenta 2.4 GHz receivers (Attack Shark, Delux and others). Listen only: nothing is ever sent.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/xenta.md`.

use std::time::{Duration, Instant};

use anyhow::Result;
use hub_core::{BatteryReading, HidInfo, Outcome};
use hub_transport::HidDevice;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub model: u8,
    pub state: u8,
    pub level: u8,
}

pub fn matches(info: &HidInfo) -> bool {
    info.vid == 0x1D57 && info.pid == 0xFA60 && info.usage_page == 0x000A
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

    pub fn reading(self) -> BatteryReading {
        let percent = match self.model {
            // ARDOR Fury V2 encodes charge tiers instead of a percentage; not ported yet.
            0x00 => None,
            // These report tens (0-10).
            0x10 | 0xB3 => self.level.checked_mul(10),
            _ => Some(self.level),
        };
        // State 2 is full on external power, 3 is charging.
        BatteryReading::fresh(percent.filter(|p| *p <= 100), Some(self.state == 3))
    }
}

/// Waits for two equal frames: every link-up starts with a false 100%.
pub fn read(device: &dyn HidDevice, timeout: Duration) -> Result<(Option<Frame>, BatteryReading)> {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    let mut buf = [0u8; 64];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok((None, BatteryReading::missing(Outcome::NoResponse)));
        }
        let len = device.read(&mut buf, left)?;
        let Some(frame) = parse(&buf[..len]) else { continue };
        if last == Some(frame) {
            return Ok((Some(frame), frame.reading()));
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
        assert_eq!(frame.reading(), BatteryReading::fresh(Some(69), Some(false)));

        let charging = parse(&[0x03, 0x0E, 0x40, 0x03, 0x51]).unwrap();
        assert_eq!(charging.model_name(), Some("Attack Shark G3 Pro"));
        assert_eq!(charging.reading(), BatteryReading::fresh(Some(81), Some(true)));
    }

    #[test]
    fn rejects_other_reports() {
        assert_eq!(parse(&[0x02, 0x50, 0x41, 0x01, 0x45]), None);
        assert_eq!(parse(&[0x03, 0x50, 0x01, 0x01, 0x45]), None);
        assert_eq!(parse(&[0x03, 0x50, 0x41, 0x01]), None);
    }

    #[test]
    fn never_invents_a_level() {
        let level = |model, level| Frame { model, state: 1, level }.reading().percent;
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
        let (_, reading) = read(&device, Duration::from_secs(1)).unwrap();
        assert_eq!(reading.percent, Some(42));
    }

    #[test]
    fn silence_is_no_response() {
        let device = Frames(RefCell::new(vec![[0x03, 0x55, 0x40, 0x01, 100]]));
        let (_, reading) = read(&device, Duration::from_millis(10)).unwrap();
        assert_eq!(reading.outcome, Outcome::NoResponse);
    }
}
