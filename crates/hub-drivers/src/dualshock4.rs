//! The light bar of the DualShock 4.
//! Ported from OpenRGB (GPL-2.0-or-later), see `docs/protocols/playstation.md`.

use anyhow::{Result, ensure};
use hub_core::{Bus, HidInfo, Rgb, Supported, Zone};
use hub_transport::{HidDevice, HidTransport};

use crate::light::{Light, LightDriver};
use crate::playstation;

/// Changes the light and leaves rumble alone, which a game may be using.
const LIGHT_ONLY: u8 = 0x02;

pub struct LightBar;

impl LightDriver for LightBar {
    fn matches(&self, info: &HidInfo) -> bool {
        playstation::is_dualshock4(info)
    }

    fn effects(&self) -> Vec<Supported> {
        Supported::software()
    }

    fn onboard(&self) -> bool {
        false
    }

    fn rivals(&self) -> &'static [(&'static str, &'static str)] {
        &[("DS4Windows", "DS4Windows")]
    }

    fn open(&self, transport: &dyn HidTransport, info: &HidInfo) -> Result<Box<dyn Light>> {
        Ok(Box::new(Pad { device: transport.open(info)?, bluetooth: info.bus == Bus::Bluetooth }))
    }
}

struct Pad {
    device: Box<dyn HidDevice>,
    bluetooth: bool,
}

impl Light for Pad {
    fn zones(&self) -> Vec<Zone> {
        vec![Zone { name: "Light bar".into(), leds: 1 }]
    }

    fn write(&self, frame: &[Rgb]) -> Result<()> {
        ensure!(frame.len() == 1, "the light bar takes one color");
        self.device.write(&report(self.bluetooth, frame[0]))
    }
}

fn report(bluetooth: bool, Rgb(r, g, b): Rgb) -> Vec<u8> {
    if !bluetooth {
        return vec![0x05, LIGHT_ONLY, 0, 0, 0, 0, r, g, b, 0, 0];
    }
    let mut report = vec![0; 78];
    report[..4].copy_from_slice(&[0x11, 0xC0, 0, LIGHT_ONLY]);
    report[8..11].copy_from_slice(&[r, g, b]);
    // Signed together with the Bluetooth header, which the system adds.
    let signature = crc32([0xA2].iter().chain(&report[..74]));
    report[74..].copy_from_slice(&signature.to_le_bytes());
    report
}

fn crc32<'a>(bytes: impl Iterator<Item = &'a u8>) -> u32 {
    !bytes.fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_report_of_each_link() {
        assert_eq!(crc32(b"123456789".iter()), 0xCBF4_3926);
        assert_eq!(report(false, Rgb(1, 2, 3)), [5, 2, 0, 0, 0, 0, 1, 2, 3, 0, 0]);
        let signed = report(true, Rgb(1, 2, 3));
        assert_eq!((signed.len(), signed[0], signed[3]), (78, 0x11, LIGHT_ONLY));
        assert_eq!(signed[6..11], [0, 0, 1, 2, 3], "rumble stays zero and unselected");
        // A CRC over data and its own CRC is a constant.
        assert_eq!(!crc32([0xA2].iter().chain(&signed)), 0xDEBB_20E3);
    }
}
