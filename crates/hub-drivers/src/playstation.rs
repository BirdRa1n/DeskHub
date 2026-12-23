//! Battery of the DualShock 4 and DualSense. Reads the regular input report; sends nothing.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/playstation.md`.

use std::time::{Duration, Instant};

use anyhow::Result;
use hub_core::{BatteryReading, Bus, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::{Driver, Found};

const WIRELESS_ADAPTER: u16 = 0x0BA0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Model {
    DualShock4,
    DualSense,
    DualSenseEdge,
}

fn model(pid: u16) -> Option<Model> {
    match pid {
        0x05C4 | 0x09CC | WIRELESS_ADAPTER => Some(Model::DualShock4),
        0x0CE6 => Some(Model::DualSense),
        0x0DF2 => Some(Model::DualSenseEdge),
        _ => None,
    }
}

pub fn is_dualshock4(info: &HidInfo) -> bool {
    PlayStation.matches(info, &[]) && model(info.pid) == Some(Model::DualShock4)
}

pub struct PlayStation;

impl Driver for PlayStation {
    fn matches(&self, info: &HidInfo, _: &[HidInfo]) -> bool {
        info.vid == 0x054C
            && model(info.pid).is_some()
            && (info.usage_page, info.usage) == (0x01, 0x05)
    }

    fn listens(&self) -> bool {
        true
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        _: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let Some(model) = model(info.pid) else { return Ok(Vec::new()) };
        let device = transport.open(info)?;
        let mut reading = read(&*device, info, Duration::from_millis(500))?;
        // A connected pad never stops sending, and Windows can keep a gone Bluetooth pad listed.
        if info.bus == Bus::Bluetooth && reading.outcome == Outcome::NoResponse {
            reading.outcome = Outcome::Offline;
        }
        Ok(vec![Found {
            slot: "pad".into(),
            unit: None,
            name: Some(
                match model {
                    Model::DualShock4 => "DualShock 4",
                    Model::DualSense => "DualSense",
                    Model::DualSenseEdge => "DualSense Edge",
                }
                .into(),
            ),
            kind: DeviceKind::Gamepad,
            link: match info.bus {
                Bus::Bluetooth => Link::Bluetooth,
                _ if info.pid == WIRELESS_ADAPTER => Link::Receiver,
                _ => Link::Usb,
            },
            reading,
            guess: None,
            coarse: true,
        }])
    }
}

fn read(device: &dyn HidDevice, info: &HidInfo, timeout: Duration) -> Result<BatteryReading> {
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 128];
    let mut answered = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // Over Bluetooth the pad sends short reports without a level until another program
            // asks for full ones. Asking ourselves would break input in older games.
            let outcome = if answered { Outcome::Unavailable } else { Outcome::NoResponse };
            return Ok(BatteryReading::missing(outcome));
        }
        let len = device.read(&mut buf, left)?;
        answered |= len > 0;
        if let Some(reading) = parse(info, &buf[..len]) {
            return Ok(reading);
        }
    }
}

fn parse(info: &HidInfo, report: &[u8]) -> Option<BatteryReading> {
    let bluetooth = info.bus == Bus::Bluetooth;
    let model = model(info.pid)?;
    let at = match (model, bluetooth, report.first()?) {
        (Model::DualShock4, false, 0x01) => 30,
        (Model::DualShock4, true, 0x11) => 32,
        (Model::DualSense | Model::DualSenseEdge, false, 0x01) => 53,
        (Model::DualSense | Model::DualSenseEdge, true, 0x31) => 54,
        _ => return None,
    };
    let value = *report.get(at)?;
    let (level, state) = (value & 0x0F, value >> 4);
    // Levels are steps of 10%; the middle of the step is the best estimate.
    let middle = (level * 10 + 5).min(100);
    Some(if model == Model::DualShock4 {
        let cable = state & 1 == 1;
        if info.pid == WIRELESS_ADAPTER && value == 0 {
            BatteryReading::missing(Outcome::Offline)
        } else if !bluetooth && info.pid != WIRELESS_ADAPTER && !cable {
            // A real pad on USB is always powered by it. This one only imitates a DualShock 4.
            BatteryReading::fresh(None, None)
        } else if cable {
            BatteryReading::fresh(Some((level * 10).min(100)), Some(level < 11))
        } else {
            BatteryReading::fresh(Some(middle), Some(false))
        }
    } else {
        match state {
            0x2 => BatteryReading::fresh(Some(100), Some(false)),
            _ => BatteryReading::fresh(Some(middle), Some(state == 0x1)),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use anyhow::bail;

    use super::*;

    fn pad(pid: u16, bus: Bus) -> HidInfo {
        HidInfo {
            vid: 0x054C,
            pid,
            bus,
            interface: -1,
            usage_page: 1,
            usage: 5,
            ..Default::default()
        }
    }

    fn report(id: u8, len: usize, at: usize, value: u8) -> Vec<u8> {
        let mut report = vec![0; len];
        report[0] = id;
        report[at] = value;
        report
    }

    #[test]
    fn reads_the_level_of_each_model_and_link() {
        let fresh = |percent, charging| Some(BatteryReading::fresh(Some(percent), Some(charging)));
        let sense_bt = pad(0x0CE6, Bus::Bluetooth);
        assert_eq!(parse(&sense_bt, &report(0x31, 78, 54, 0x07)), fresh(75, false));
        assert_eq!(parse(&sense_bt, &report(0x31, 78, 54, 0x14)), fresh(45, true));
        assert_eq!(parse(&sense_bt, &report(0x31, 78, 54, 0x2A)), fresh(100, false));
        assert_eq!(parse(&pad(0x0CE6, Bus::Usb), &report(0x01, 64, 53, 0x09)), fresh(95, false));
        assert_eq!(
            parse(&pad(0x09CC, Bus::Bluetooth), &report(0x11, 78, 32, 0x05)),
            fresh(55, false)
        );
        let four_usb = pad(0x05C4, Bus::Usb);
        assert_eq!(parse(&four_usb, &report(0x01, 64, 30, 0x18)), fresh(80, true));
        assert_eq!(parse(&four_usb, &report(0x01, 64, 30, 0x1B)), fresh(100, false));
    }

    #[test]
    fn never_invents_a_level() {
        let imitation = parse(&pad(0x05C4, Bus::Usb), &report(0x01, 64, 30, 0)).unwrap();
        assert_eq!(imitation.percent, None);
        let empty_adapter = parse(&pad(0x0BA0, Bus::Usb), &report(0x01, 64, 30, 0)).unwrap();
        assert_eq!(empty_adapter.outcome, Outcome::Offline);
        assert_eq!(parse(&pad(0x05C4, Bus::Usb), &[0x01, 0, 0]), None);
        assert_eq!(parse(&pad(0x05C4, Bus::Usb), &[]), None);
    }

    struct ShortReports(Cell<bool>);

    impl HidDevice for ShortReports {
        fn send_feature(&self, _: &[u8]) -> Result<()> {
            bail!("must not change the report mode")
        }
        fn get_feature(&self, _: &mut [u8]) -> Result<usize> {
            bail!("must not change the report mode")
        }
        fn read(&self, buf: &mut [u8], _: Duration) -> Result<usize> {
            std::thread::sleep(Duration::from_millis(1));
            if !self.0.get() {
                return Ok(0);
            }
            buf[0] = 0x01;
            Ok(10)
        }
    }

    #[test]
    fn short_bluetooth_reports_are_unavailable_not_silent() {
        let info = pad(0x05C4, Bus::Bluetooth);
        let outcome = |sends| {
            read(&ShortReports(Cell::new(sends)), &info, Duration::from_millis(20)).unwrap().outcome
        };
        assert_eq!(outcome(true), Outcome::Unavailable);
        assert_eq!(outcome(false), Outcome::NoResponse);
    }
}
