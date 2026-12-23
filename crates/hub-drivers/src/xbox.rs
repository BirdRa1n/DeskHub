//! Xbox controllers, over any link, through Windows.Gaming.Input.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/xbox.md`.

use std::thread::sleep;
use std::time::Duration;

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link};
use hub_transport::HidTransport;
use windows::Gaming::Input::{IGameControllerBatteryInfo, RawGameController};
use windows::System::Power::BatteryStatus;
use windows::core::Interface;

use crate::{Driver, Found};

const MICROSOFT: u16 = 0x045E;
const GAMESIR: u16 = 0x3537;
const EIGHT_BIT_DO: u16 = 0x2DC8;

pub struct Xbox;

impl Driver for Xbox {
    /// Windows gives every Xbox controller a HID device. It has no level, but it tells that
    /// there is one to ask Windows about.
    fn matches(&self, info: &HidInfo, _: &[HidInfo]) -> bool {
        info.vid == MICROSOFT
            && (info.usage_page, info.usage) == (0x01, 0x05)
            && info.path.to_ascii_lowercase().contains("&ig_")
            && has_real_level(info.vid, info.pid)
    }

    /// Returns every controller, not only the one behind `info`: Windows does not link the two.
    fn poll(&self, _: &dyn HidTransport, _: &HidInfo, _: &[HidInfo]) -> Result<Vec<Found>> {
        let mut controllers = RawGameController::RawGameControllers()?;
        if controllers.Size()? == 0 {
            // The first call in a process only starts to fill the list.
            sleep(Duration::from_millis(300));
            controllers = RawGameController::RawGameControllers()?;
        }
        // One failing controller must not hide the others.
        Ok(controllers.into_iter().filter_map(|c| read(&c).ok().flatten()).collect())
    }

    fn listens(&self) -> bool {
        true
    }
}

/// Xbox 360 controllers and those that imitate one have no measured level, and Windows then
/// reports a constant 100%.
fn has_real_level(vid: u16, pid: u16) -> bool {
    match vid {
        MICROSOFT => !matches!(pid, 0x028E | 0x02A1 | 0x0719),
        GAMESIR => true,
        EIGHT_BIT_DO => pid == 0x2072,
        _ => false,
    }
}

/// `None` for a controller without a battery in it.
fn read(controller: &RawGameController) -> Result<Option<Found>> {
    let (vid, pid) = (controller.HardwareVendorId()?, controller.HardwareProductId()?);
    if !has_real_level(vid, pid) {
        return Ok(None);
    }
    let Ok(report) = controller.cast::<IGameControllerBatteryInfo>()?.TryGetBatteryReport() else {
        return Ok(None);
    };
    let status = report.Status()?;
    let capacity = |value: windows::core::Result<windows::Foundation::IReference<i32>>| {
        value.and_then(|v| v.Value()).unwrap_or(0)
    };
    let remaining = capacity(report.RemainingCapacityInMilliwattHours());
    let full = capacity(report.FullChargeCapacityInMilliwattHours());
    if status == BatteryStatus::NotPresent || full <= 0 {
        return Ok(None);
    }
    let name = match (vid, pid) {
        // These introduce themselves as a generic Xbox One controller.
        (GAMESIR, _) => "GameSir controller".into(),
        (EIGHT_BIT_DO, _) => "8BitDo Ultimate 3 Controller for Xbox".into(),
        _ => controller.DisplayName()?.to_string_lossy(),
    };
    let id = controller.NonRoamableId()?.to_string_lossy();
    let id: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
    let link = if controller.IsWireless()? { Link::Receiver } else { Link::Usb };
    let reading =
        BatteryReading::fresh(percent(remaining, full), Some(status == BatteryStatus::Charging));
    Ok(Some(Found {
        slot: id.clone(),
        unit: Some(format!("xbox:{id}")),
        ..Found::new(&name, DeviceKind::Gamepad, link, reading)
    }))
}

fn percent(remaining: i32, full: i32) -> Option<u8> {
    let level = i64::from(remaining) * 100 / i64::from(full);
    u8::try_from(level).ok().filter(|l| *l <= 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_controllers_with_a_measured_level() {
        let pad = |pid, path: &str| HidInfo {
            path: path.into(),
            vid: MICROSOFT,
            pid,
            usage_page: 1,
            usage: 5,
            ..Default::default()
        };
        let matches = |info: HidInfo| Xbox.matches(&info, &[]);
        assert!(matches(pad(0x02FF, r"\\?\HID#VID_045E&PID_02FF&IG_00#8&1#{4d1e}")));
        assert!(!matches(pad(0x028E, r"\\?\HID#VID_045E&PID_028E&IG_00#8&1#{4d1e}")));
        assert!(!matches(pad(0x02FF, r"\\?\HID#VID_045E&PID_02FF#8&1#{4d1e}")));
    }

    #[test]
    fn never_reports_an_impossible_level() {
        assert_eq!(percent(750, 1000), Some(75));
        assert_eq!(percent(0, 1000), Some(0));
        assert_eq!(percent(1200, 1000), None);
        assert_eq!(percent(-1, 1000), Some(0));
        assert_eq!(percent(-500, 1000), None);
    }

    /// Runs on any PC: the call must work without a controller and without a window.
    #[test]
    fn windows_answers_without_a_controller() {
        RawGameController::RawGameControllers().unwrap().Size().unwrap();
    }
}
