//! Corsair wireless headsets, mice and keyboards.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/corsair.md`.

use std::cell::Cell;

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::query::{Model, ms, no_answer, percent, query};
use crate::{Driver, Found, catalog};

const VID: u16 = 0x1B1C;

pub struct Corsair;

impl Driver for Corsair {
    fn matches(&self, info: &HidInfo, present: &[HidInfo]) -> bool {
        Model::matches(MODELS, info, present)
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        Model::poll(MODELS, transport, info, present)
    }
}

const MODELS: &[Model] = &[
    // Void, HS70 and older Virtuoso headsets.
    Model {
        vid: VID,
        pids: &[
            0x0A14, 0x0A16, 0x0A17, 0x0A1A, 0x0A1D, 0x0A2B, 0x0A38, 0x0A4F, 0x0A51, 0x0A52, 0x0A55,
            0x0A56, 0x0A75, 0x1B1C, 0x1B23, 0x1B27, 0x1B29, 0x1B2A,
        ],
        accept: |i| matches!(i.usage_page, 0xFFC5 | 0xFF00) && i.sizes.output > 0,
        read: void,
    },
    Model {
        vid: VID,
        pids: &[0x2B28, 0x2B2A, 0x2B34, 0x2B35],
        accept: |i| {
            (i.usage_page, i.usage) == (0xFF02, 0x0002)
                && i.sizes.output >= COMPX_LEN as u16
                && i.sizes.input >= COMPX_LEN as u16
        },
        read: compx,
    },
    // The reference asks every product with the FF42 collection. Hubs and coolers have it too,
    // so only products that it names are listed here.
    Model {
        vid: VID,
        pids: &[
            0x0A3D, 0x0A3E, 0x0A62, 0x0A64, 0x0A6B, 0x0A97, 0x1BA6, 0x1BDC, 0x2A02, 0x2A03, 0x2A08,
            0x2B00, 0x2B22,
        ],
        accept: |i| {
            matches!(i.sizes.output, 64 | 65)
                && matches!(i.sizes.input, 64 | 65)
                && (i.usage_page >= 0xFF00 || i.interface == 4)
        },
        read: bragi,
    },
];

/// Reply: `[_][_][level, bit 7 = microphone up][_][state]`.
fn void(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let reply = query(device, &[0xC9, 0x64], ms(1000), |r| r.len() >= 5)?.ok_or_else(no_answer)?;
    let reading = match reply[4] {
        0 => BatteryReading::missing(Outcome::Offline),
        state @ (1 | 2 | 4 | 5) => {
            BatteryReading::fresh(percent(reply[2] & 0x7F), Some(state >= 4))
        }
        _ => BatteryReading::fresh(None, None),
    };
    let name = or(&info.product, "Corsair wireless headset");
    Ok(vec![Found::new(name, DeviceKind::Headset, Link::Receiver, reading)])
}

fn or<'a>(product: &'a str, fallback: &'a str) -> &'a str {
    if product.is_empty() { fallback } else { product }
}

const COMPX_LEN: usize = 17;

fn compx_checksum(report: &[u8]) -> u8 {
    report[..COMPX_LEN - 1].iter().fold(0x55, |sum: u8, b| sum.wrapping_sub(*b))
}

fn compx_query(device: &dyn HidDevice, command: u8) -> Result<Option<Vec<u8>>> {
    let mut request = [0u8; COMPX_LEN];
    request[..2].copy_from_slice(&[0x08, command]);
    request[COMPX_LEN - 1] = compx_checksum(&request);
    query(device, &request, ms(500), |r| {
        r.len() >= COMPX_LEN && r[..2] == [0x08, command] && r[16] == compx_checksum(r)
    })
}

fn compx(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let link = compx_query(device, 0x03)?;
    let reading = if link.as_ref().is_some_and(|r| r[6] == 0) {
        BatteryReading::missing(Outcome::Offline)
    } else {
        match compx_query(device, 0x04)? {
            Some(r) => BatteryReading::fresh(percent(r[6]), Some(r[7] != 0)),
            None if link.is_some() => BatteryReading::missing(Outcome::Asleep),
            None => return Err(no_answer()),
        }
    };
    let name = match info.pid {
        0x2B34 => "Corsair Sabre V2 Pro Wireless MG",
        0x2B35 => "Corsair Sabre V2 Pro Wireless CF",
        _ => "Corsair Sabre V2 Pro Ultralight",
    };
    Ok(vec![Found::new(name, DeviceKind::Mouse, Link::Receiver, reading)])
}

const BATTERY: u8 = 0x0F;
const CHARGE_STATE: u8 = 0x10;
const PRODUCT_ID: u8 = 0x12;
/// On a receiver: bit N is set while child N is connected.
const CHILDREN: u8 = 0x36;
/// The device itself. Children 1 to 7 of a receiver follow.
const SELF: u8 = 0x08;

#[derive(Clone, Copy, PartialEq)]
enum Framing {
    /// `02 <target> 02 <property>`, answered by `02 <source> 02 <status> <value>`.
    Prefixed,
    /// The same without the leading `02`, on newer receivers.
    Plain,
}

struct Bragi<'a> {
    device: &'a dyn HidDevice,
    numbered: bool,
    /// The framing that this device answered to.
    framing: Cell<Option<Framing>>,
}

impl Bragi<'_> {
    /// Only ever reads: the device is never switched to software control.
    fn get(&self, target: u8, property: u8) -> Option<u32> {
        [Framing::Prefixed, Framing::Plain]
            .into_iter()
            .filter(|f| self.framing.get().is_none_or(|known| known == *f))
            .find_map(|framing| {
                let value = self.get_framed(framing, target, property)?;
                self.framing.set(Some(framing));
                Some(value)
            })
    }

    fn get_framed(&self, framing: Framing, target: u8, property: u8) -> Option<u32> {
        let get = [target, 0x02, property];
        let request = match framing {
            Framing::Plain => [&[0x00][..], &get].concat(),
            Framing::Prefixed if self.numbered => [&[0x02][..], &get].concat(),
            Framing::Prefixed => [&[0x00, 0x02][..], &get].concat(),
        };
        let skip = usize::from(framing == Framing::Prefixed);
        let source = target & 0x07;
        // A failed write only means that this framing does not fit the device.
        let reply = query(self.device, &request, ms(300), |r| {
            r.len() >= skip + 7 && r[skip..skip + 2] == [source, 0x02]
        })
        .ok()??;
        match reply[skip + 2..] {
            [0x00, a, b, c, d, ..] => Some(u32::from_le_bytes([a, b, c, d])),
            _ => None,
        }
    }

    /// In tenths of a percent. 0 and nonsense show up right after a device wakes.
    fn level(&self, target: u8) -> Option<u32> {
        let mut level = self.get(target, BATTERY)?;
        for _ in 0..2 {
            if (1..=1000).contains(&level) {
                break;
            }
            level = self.get(target, BATTERY)?;
        }
        Some(level).filter(|l| *l <= 1000)
    }
}

fn bragi(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let bragi = Bragi { device, numbered: info.sizes.output == 64, framing: Cell::new(None) };
    let children = bragi.get(SELF, CHILDREN);
    let connected = |i: &u8| match children {
        Some(bits) if bits & 0xFE != 0 => bits >> i & 1 != 0,
        _ => *i <= 3,
    };
    let mut list = Vec::new();
    for child in (1..=7).filter(connected) {
        if let Some(level) = bragi.level(SELF | child) {
            let pid = bragi.get(SELF | child, PRODUCT_ID).unwrap_or(0);
            let (name, kind) = child_model(pid, info);
            list.push(Found {
                slot: child.to_string(),
                ..Found::new(
                    &name,
                    kind,
                    Link::Receiver,
                    bragi_reading(&bragi, SELF | child, level),
                )
            });
        }
    }
    if list.is_empty()
        && let Some(level) = bragi.level(SELF)
    {
        let name = or(&info.product, "Corsair wireless device");
        let kind = match catalog::guess_kind(name, &[]) {
            DeviceKind::Other if is_headset(info.pid.into()) => DeviceKind::Headset,
            kind => kind,
        };
        list.push(Found::new(name, kind, Link::Usb, bragi_reading(&bragi, SELF, level)));
    }
    // A receiver that answers with nothing connected is not a failure.
    if list.is_empty() && children.is_none() { Err(no_answer()) } else { Ok(list) }
}

fn bragi_reading(bragi: &Bragi, target: u8, level: u32) -> BatteryReading {
    // 3 is fully charged.
    let charging = bragi.get(target, CHARGE_STATE).map(|state| state == 1);
    BatteryReading::fresh(Some(((level + 5) / 10) as u8), charging)
}

/// Headsets and their receivers use the ids 0Axx and 2Axx.
fn is_headset(pid: u32) -> bool {
    matches!(pid >> 8, 0x0A | 0x2A)
}

fn child_model(pid: u32, receiver: &HidInfo) -> (String, DeviceKind) {
    let product = Some(&receiver.product).filter(|p| !p.is_empty() && !p.contains("Receiver"));
    match pid {
        0x1B7E => ("Corsair Dark Core RGB Pro SE".into(), DeviceKind::Mouse),
        _ if is_headset(pid) || pid == 0 && is_headset(receiver.pid.into()) => {
            let name = product.map_or("Corsair wireless headset", |p| p);
            (name.into(), DeviceKind::Headset)
        }
        _ => {
            let name = product.map_or("Corsair wireless device", |p| p);
            // The receiver's own name says nothing about a child that has another id.
            let kind = catalog::guess_kind(name, &[]);
            (name.into(), if kind == DeviceKind::Headset { DeviceKind::Other } else { kind })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Fake, hid, report};

    fn receiver(pid: u16, len: u16) -> HidInfo {
        HidInfo {
            product: "Corsair SLIPSTREAM WIRELESS USB Receiver".into(),
            ..hid(VID, pid, (0xFF42, 1), (len, len, 0))
        }
    }

    /// Answers GETs for `(target, property)` in one framing and stays silent otherwise.
    fn device(framing: Framing, values: &'static [(u8, u8, u32)]) -> Fake {
        Fake::new(move |info, r| {
            let get = match (framing, info.sizes.output) {
                (Framing::Prefixed, 64) => r.strip_prefix(&[0x02]),
                (Framing::Prefixed, _) => r.strip_prefix(&[0x00, 0x02]),
                (Framing::Plain, _) => r.strip_prefix(&[0x00]),
            };
            let Some(&[target, 0x02, property]) = get else { return Some(vec![]) };
            let value = values.iter().find(|v| (v.0, v.1) == (target, property));
            let status = if value.is_some() { 0 } else { 5 };
            let value = value.map_or(0, |v| v.2).to_le_bytes();
            let mut reply = vec![target & 7, 0x02, status];
            reply.extend(value);
            if framing == Framing::Prefixed {
                reply.insert(0, 0x02);
            }
            // An unrelated notification comes first.
            Some(vec![report(64, &[0x03, 0x00, 0x01]), report(64, &reply)])
        })
    }

    #[test]
    fn reads_the_children_of_a_receiver_in_both_framings() {
        const VALUES: &[(u8, u8, u32)] = &[
            (0x08, CHILDREN, 0b10_0010),
            (0x09, BATTERY, 874),
            (0x09, CHARGE_STATE, 1),
            (0x09, PRODUCT_ID, 0x1B7E),
            (0x0D, BATTERY, 1000),
            (0x0D, CHARGE_STATE, 2),
            (0x0D, PRODUCT_ID, 0x0A6B),
        ];
        for (framing, len) in
            [(Framing::Prefixed, 64), (Framing::Prefixed, 65), (Framing::Plain, 65)]
        {
            let found = device(framing, VALUES).poll(&[receiver(0x1BDC, len)]).unwrap();
            let seen: Vec<_> =
                found.iter().map(|f| (&*f.slot, f.name.as_deref().unwrap(), f.kind)).collect();
            assert_eq!(
                seen,
                [
                    ("1", "Corsair Dark Core RGB Pro SE", DeviceKind::Mouse),
                    ("5", "Corsair wireless headset", DeviceKind::Headset),
                ]
            );
            assert_eq!(found[0].reading, BatteryReading::fresh(Some(87), Some(true)));
            assert_eq!(found[1].reading, BatteryReading::fresh(Some(100), Some(false)));
        }
    }

    #[test]
    fn a_cabled_device_answers_for_itself() {
        let info = HidInfo { product: "SCIMITAR ELITE".into(), ..receiver(0x2B22, 65) };
        let found = device(Framing::Plain, &[(0x08, BATTERY, 455)]).poll(&[info]).unwrap();
        assert_eq!((found.len(), found[0].link), (1, Link::Usb));
        assert_eq!(found[0].reading, BatteryReading::fresh(Some(46), None));
    }

    #[test]
    fn tells_an_empty_receiver_from_silence() {
        let empty = device(Framing::Plain, &[(0x08, CHILDREN, 0)]);
        assert!(empty.poll(&[receiver(0x2B00, 65)]).unwrap().is_empty());
        assert!(Fake::new(|_, _| Some(vec![])).poll(&[receiver(0x2B00, 65)]).is_err());
        let nonsense = device(Framing::Plain, &[(0x09, BATTERY, 5000)]);
        assert!(nonsense.poll(&[receiver(0x2B00, 65)]).is_err());
    }

    #[test]
    fn hubs_and_coolers_are_never_asked() {
        let hub = receiver(0x0C1C, 65);
        assert!(!Corsair.matches(&hub, std::slice::from_ref(&hub)));
    }

    #[test]
    fn reads_void_headsets() {
        let read = |state: [u8; 5]| {
            let fake = Fake::new(move |_, r| {
                assert_eq!(r, [0xC9, 0x64]);
                Some(vec![state.to_vec()])
            });
            fake.poll(&[hid(VID, 0x0A14, (0xFFC5, 1), (64, 64, 0))]).unwrap()[0].reading
        };
        assert_eq!(read([0x64, 0, 0x80 | 55, 0, 1]), BatteryReading::fresh(Some(55), Some(false)));
        assert_eq!(read([0x64, 0, 90, 0, 5]), BatteryReading::fresh(Some(90), Some(true)));
        assert_eq!(read([0x64, 0, 90, 0, 0]).outcome, Outcome::Offline);
        assert_eq!(read([0x64, 0, 120, 0, 1]).percent, None);
    }

    #[test]
    fn reads_compx_mice() {
        let read = |link: u8, level: Option<u8>, damage: u8| {
            let fake = Fake::new(move |_, r| {
                assert_eq!((r.len(), r[16]), (COMPX_LEN, compx_checksum(r)));
                let mut reply = report(COMPX_LEN, &r[..2]);
                match (r[1], level) {
                    (0x03, _) => reply[6] = link,
                    (0x04, Some(level)) => reply[6..10].copy_from_slice(&[level, 1, 0x0F, 0xA0]),
                    _ => return Some(vec![]),
                }
                reply[16] = compx_checksum(&reply) ^ damage;
                Some(vec![reply])
            });
            fake.poll(&[hid(VID, 0x2B2A, (0xFF02, 2), (17, 17, 0))])
        };
        assert_eq!(
            read(1, Some(64), 0).unwrap()[0].reading,
            BatteryReading::fresh(Some(64), Some(true))
        );
        assert_eq!(read(0, None, 0).unwrap()[0].reading.outcome, Outcome::Offline);
        assert_eq!(read(1, None, 0).unwrap()[0].reading.outcome, Outcome::Asleep);
        assert!(read(1, Some(64), 1).is_err(), "bad checksum");
    }
}
