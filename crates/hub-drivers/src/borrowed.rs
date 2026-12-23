//! Devices that only the drivers of Wireless-Device-Battery-Monitor know, see
//! `docs/protocols/wdbm.md`.

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::HidTransport;
use hub_wdbm::{Device, Kind};

use crate::catalog::is_bootloader;
use crate::{Driver, Found, driver_for};

/// Looks for its devices itself, so it belongs to no collection.
pub struct Borrowed;

impl Driver for Borrowed {
    fn matches(&self, _: &HidInfo, _: &[HidInfo]) -> bool {
        false
    }

    fn poll(&self, _: &dyn HidTransport, _: &HidInfo, present: &[HidInfo]) -> Result<Vec<Found>> {
        // Queries can make this receiver drop its headset.
        let mut skip = vec![(0x03F0, 0x0D93)];
        let ours = |info: &&HidInfo| {
            is_bootloader(&info.product)
                || driver_for(info, present).is_some_and(|d| d.reads_battery())
        };
        skip.extend(present.iter().filter(ours).map(|i| (i.vid, i.pid)));
        skip.sort_unstable();
        skip.dedup();
        Ok(hub_wdbm::poll(&skip).into_iter().filter(|d| !d.name.is_empty()).map(found).collect())
    }
}

fn found(device: Device) -> Found {
    let (vid, pid) = device.ids;
    let reading = match device.percent {
        _ if !device.connected => BatteryReading::missing(Outcome::Offline),
        _ if device.asleep => BatteryReading::missing(Outcome::Asleep),
        None if device.charging == Some(true) => BatteryReading::missing(Outcome::Wired),
        None => BatteryReading::missing(Outcome::Unavailable),
        percent => BatteryReading::fresh(percent, device.charging),
    };
    let via = device.via.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| via.contains(word));
    Found {
        // Where the product is known, the place in it, as for the other drivers.
        unit: (vid != 0 && pid != 0).then(|| format!("{vid:04x}:{pid:04x}:{}", device.key)),
        slot: device.key,
        name: Some(device.name),
        kind: match device.kind {
            Kind::Mouse => DeviceKind::Mouse,
            Kind::Keyboard => DeviceKind::Keyboard,
            Kind::Headset => DeviceKind::Headset,
            Kind::Gamepad => DeviceKind::Gamepad,
            Kind::Microphone => DeviceKind::Microphone,
            Kind::Phone | Kind::Speaker | Kind::Touchpad | Kind::Other => DeviceKind::Other,
        },
        link: if has(&["bluetooth"]) {
            Link::Bluetooth
        } else if has(&["2.4", "receiver", "dongle", "adapter", "station", "lightspeed"]) {
            Link::Receiver
        } else if has(&["cable"]) {
            Link::Usb
        } else {
            Link::Unknown
        },
        reading,
        guess: None,
        coarse: device.coarse,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Device {
        Device {
            key: "vendor:1".into(),
            name: "Mouse".into(),
            ids: (0x373E, 0x0042),
            kind: Kind::Mouse,
            percent: Some(80),
            charging: None,
            asleep: false,
            connected: true,
            coarse: false,
            via: "2.4 GHz receiver".into(),
        }
    }

    #[test]
    fn keeps_apart_why_there_is_no_level() {
        let outcome = |device| found(device).reading.outcome;
        let fresh = found(device());
        assert_eq!((fresh.reading.percent, fresh.link), (Some(80), Link::Receiver));
        assert_eq!(fresh.unit.as_deref(), Some("373e:0042:vendor:1"));
        assert_eq!(outcome(Device { asleep: true, ..device() }), Outcome::Asleep);
        assert_eq!(outcome(Device { connected: false, ..device() }), Outcome::Offline);
        assert_eq!(outcome(Device { percent: None, ..device() }), Outcome::Unavailable);
        let cable = Device { percent: None, charging: Some(true), ..device() };
        assert_eq!(outcome(cable), Outcome::Wired);
        let bluetooth = found(Device { ids: (0, 0), via: "Bluetooth LE".into(), ..device() });
        assert_eq!((bluetooth.unit, bluetooth.link), (None, Link::Bluetooth));
    }
}
