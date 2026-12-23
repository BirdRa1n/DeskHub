//! Rongyuan 2.4 GHz receivers (Attack Shark, Akko, Ajazz and others).
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/rongyuan.md`.

use std::thread::sleep;
use std::time::Duration;

use anyhow::Result;
use hub_core::{BatteryReading, HidInfo, Outcome};
use hub_transport::HidDevice;

const REPORT_LEN: usize = 65;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub keyboard: BatteryReading,
    pub mouse: BatteryReading,
}

pub fn matches(info: &HidInfo) -> bool {
    info.vid == 0x3151
        && info.pid == 0x4011
        && info.interface == 2
        && info.usage_page == 0xFFFF
        && info.usage == 0x0002
}

/// Layout: `[report id][ok][keyboard %][mouse %][keyboard offline][mouse offline][ready]`.
pub fn parse(reply: &[u8]) -> Option<Status> {
    let &[_, _, keyboard, mouse, keyboard_off, mouse_off, ready, ..] = reply else { return None };
    if [keyboard, mouse, keyboard_off, mouse_off, ready] == [0; 5] {
        return None; // the receiver has not filled the answer yet
    }
    let slot = |level: u8, offline: u8| {
        if offline != 0 {
            BatteryReading::missing(Outcome::Offline)
        } else {
            BatteryReading::fresh(Some(level).filter(|l| (1..=100).contains(l)), None)
        }
    };
    Some(Status { keyboard: slot(keyboard, keyboard_off), mouse: slot(mouse, mouse_off) })
}

/// Sends only the read-only status query (0xF7).
pub fn read(device: &dyn HidDevice) -> Result<Option<Status>> {
    for attempt in 0..3 {
        if attempt > 0 {
            sleep(Duration::from_millis(100));
        }
        let mut query = [0u8; REPORT_LEN];
        query[1] = 0xF7;
        device.send_feature(&query)?;
        sleep(Duration::from_millis(20));
        let mut reply = [0u8; REPORT_LEN];
        let len = device.get_feature(&mut reply)?;
        if let Some(status) = parse(&reply[..len.min(REPORT_LEN)]) {
            return Ok(Some(status));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn reads_both_slots() {
        let status = parse(&[0, 0, 0, 64, 1, 0, 1, 2]).unwrap();
        assert_eq!(status.keyboard, BatteryReading::missing(Outcome::Offline));
        assert_eq!(status.mouse, BatteryReading::fresh(Some(64), None));
    }

    #[test]
    fn rejects_short_and_empty_replies() {
        assert_eq!(parse(&[0, 1, 80]), None);
        assert_eq!(parse(&[0; REPORT_LEN]), None);
    }

    #[test]
    fn out_of_range_level_is_unknown() {
        assert_eq!(parse(&[0, 0, 0, 0, 0, 1, 1]).unwrap().keyboard.percent, None);
        assert_eq!(parse(&[0, 0, 200, 0, 0, 1, 1]).unwrap().keyboard.percent, None);
    }

    struct SlowReceiver(Cell<u8>);

    impl HidDevice for SlowReceiver {
        fn send_feature(&self, data: &[u8]) -> Result<()> {
            assert_eq!((data.len(), data[1]), (REPORT_LEN, 0xF7));
            assert!(data[2..].iter().all(|b| *b == 0));
            Ok(())
        }
        fn get_feature(&self, buf: &mut [u8]) -> Result<usize> {
            self.0.set(self.0.get() + 1);
            if self.0.get() == 2 {
                buf[2] = 55;
                buf[5] = 1;
            }
            Ok(buf.len())
        }
        fn read(&self, _: &mut [u8], _: Duration) -> Result<usize> {
            unreachable!()
        }
    }

    #[test]
    fn retries_until_the_receiver_answers() {
        let status = read(&SlowReceiver(Cell::new(0))).unwrap().unwrap();
        assert_eq!(status.keyboard.percent, Some(55));
    }
}
