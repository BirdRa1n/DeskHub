//! SteelSeries wireless headsets and mice.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/steelseries.md`.

use std::time::Instant;

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::query::{Model, drain, ms, no_answer, percent, query, scale};
use crate::{Driver, Found};

const VID: u16 = 0x1038;

pub struct SteelSeries;

impl Driver for SteelSeries {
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

fn at_ff43(i: &HidInfo) -> bool {
    (i.usage_page, i.usage) == (0xFF43, 0x0202)
}

fn at_ffc0(i: &HidInfo) -> bool {
    (i.usage_page, i.usage) == (0xFFC0, 0x0001)
}

fn on_interface<const N: i32>(i: &HidInfo) -> bool {
    i.interface == N && i.sizes.output > 0
}

const MODELS: &[Model] = &[
    model(&[0x12B3, 0x12B6, 0x12D7], at_ff43, arctis_1),
    model(&[0x1252, 0x1260, 0x12AD], at_ff43, arctis_7),
    model(&[0x12C2], on_interface::<0>, arctis_9),
    model(&[0x1290], on_interface::<0>, arctis_pro),
    model(&[0x12E0, 0x12E5, 0x225D], on_interface::<4>, nova_pro),
    model(
        &[
            0x2202, 0x2206, 0x220A, 0x220E, 0x2212, 0x2216, 0x2232, 0x2236, 0x223A, 0x2253, 0x2255,
            0x2258, 0x2264, 0x2269, 0x226D, 0x227A, 0x227E, 0x229E, 0x22A1, 0x22A4, 0x22A5, 0x22A7,
            0x22A9, 0x22AB, 0x22AD, 0x230A, 0x2317,
        ],
        at_ffc0,
        nova,
    ),
    model(
        &[
            0x1838, 0x183A, 0x1840, 0x1842, 0x1848, 0x184A, 0x1852, 0x1854, 0x1858, 0x185A, 0x185C,
            0x185E, 0x1860, 0x1874, 0x1878, 0x187A, 0x1890, 0x1892,
        ],
        on_interface::<3>,
        aerox,
    ),
    model(&[0x1830, 0x1872], on_interface::<3>, rival),
    model(&[0x1726, 0x172B], on_interface::<0>, rival),
    model(&[0x1880], on_interface::<2>, rival_pro),
];

const fn model(
    pids: &'static [u16],
    accept: fn(&HidInfo) -> bool,
    read: fn(&dyn HidDevice, &HidInfo) -> Result<Vec<Found>>,
) -> Model {
    Model { vid: VID, pids, accept, read }
}

/// These headsets answer in order and do not repeat the command. Returns N bytes or more.
fn ask<const N: usize>(device: &dyn HidDevice, request: &[u8]) -> Result<[u8; N]> {
    let reply = query(device, request, ms(1000), |r| r.len() >= N)?.ok_or_else(no_answer)?;
    Ok(std::array::from_fn(|i| reply[i]))
}

fn headset(name: &str, reading: BatteryReading, coarse: bool) -> Result<Vec<Found>> {
    Ok(vec![Found { coarse, ..Found::new(name, DeviceKind::Headset, Link::Receiver, reading) }])
}

const OFFLINE: BatteryReading =
    BatteryReading { outcome: Outcome::Offline, percent: None, charging: None };

fn arctis_1(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let [_, _, state, level] = ask(device, &[0x06, 0x12])?;
    let on = BatteryReading::fresh(percent(level), None);
    headset("SteelSeries Arctis 1 Wireless", if state == 1 { OFFLINE } else { on }, false)
}

fn arctis_7(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let [_, _, level] = ask(device, &[0x06, 0x18])?;
    let on = BatteryReading::fresh(percent(level), None);
    let name = if info.pid == 0x1252 { "SteelSeries Arctis Pro" } else { "SteelSeries Arctis 7" };
    headset(name, if level == 0 { OFFLINE } else { on }, false)
}

fn arctis_9(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let [_, _, _, level, state] = ask(device, &[0x00, 0x20])?;
    let reading = BatteryReading::fresh(Some(scale(level, 0x64, 0x9A)), Some(state == 1));
    headset("SteelSeries Arctis 9", reading, false)
}

fn arctis_pro(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    // Some firmware may number its reports, so the command is also tried as the report id.
    let command = |command| {
        ask::<1>(device, &[0x00, command, 0xAA]).or_else(|_| ask(device, &[command, 0xAA]))
    };
    let reading = if command(0x41)? == [0x02] {
        OFFLINE
    } else {
        let [level] = command(0x40)?;
        BatteryReading::fresh((level <= 4).then(|| scale(level, 0, 4)), None)
    };
    headset("SteelSeries Arctis Pro Wireless", reading, true)
}

fn nova_pro(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let reply: [u8; 16] = ask(device, &[0x06, 0xB0])?;
    let level = (reply[6] <= 8).then(|| scale(reply[6], 0, 8));
    let on = BatteryReading::fresh(level, Some(reply[15] == 0x02));
    let reading = if reply[15] == 0x01 { OFFLINE } else { on };
    headset("SteelSeries Arctis Nova Pro Wireless", reading, true)
}

/// One request for the whole family; what the status block means depends on the model.
fn nova(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let r: [u8; 7] = ask(device, &[0x00, 0xB0])?;
    let steps = |level: u8| (level <= 4).then(|| scale(level, 0, 4));
    let (name, connected, level, charging, coarse) = match info.pid {
        0x220E | 0x2212 | 0x2216 | 0x2236 => {
            ("SteelSeries Arctis 7+", r[1] != 1, steps(r[2]), Some(r[3] == 1), true)
        }
        0x2232 | 0x2253 | 0x2255 | 0x2264 | 0x2269 | 0x226D => {
            let name = match info.pid {
                0x2232 => "SteelSeries Arctis Nova 5",
                0x2269 | 0x226D => "SteelSeries Arctis Nova 3P Wireless",
                _ => "SteelSeries Arctis Nova 5X",
            };
            (name, r[1] != 2, percent(r[3]), Some(r[4] == 1), false)
        }
        0x230A | 0x2317 => {
            // The lower of the buds that are out of the case.
            let bud = |state: u8, level: u8| (state == 3).then_some(level);
            let level = [bud(r[3], r[5]), bud(r[4], r[6])].into_iter().flatten().min();
            let name = if info.pid == 0x2317 {
                "SteelSeries Arctis GameBuds X"
            } else {
                "SteelSeries Arctis GameBuds"
            };
            (name, level.is_some(), level.and_then(percent), None, false)
        }
        _ => {
            let coarse = matches!(info.pid, 0x2202 | 0x2206 | 0x220A | 0x223A | 0x227A | 0x22A4);
            let level = if coarse { steps(r[2]) } else { percent(r[2]) };
            ("SteelSeries Arctis Nova 7", r[3] != 0, level, Some(matches!(r[3], 1 | 2)), coarse)
        }
    };
    headset(name, if connected { BatteryReading::fresh(level, charging) } else { OFFLINE }, coarse)
}

/// `unit` is the product id of the receiver, also on the cable.
fn mouse(name: &str, unit: u16, wired: bool, reading: BatteryReading) -> Vec<Found> {
    let link = if wired { Link::Usb } else { Link::Receiver };
    vec![Found {
        unit: Some(format!("steelseries:{unit:04x}")),
        ..Found::new(name, DeviceKind::Mouse, link, reading)
    }]
}

/// SteelSeries GG talks on the same interface and the receiver only answers the last request,
/// so ours is repeated. `None` when the receiver says that it cannot reach the mouse.
fn ask_until_echo(device: &dyn HidDevice, command: u8, min_len: usize) -> Result<Option<Vec<u8>>> {
    drain(device)?;
    let deadline = Instant::now() + ms(1000);
    let mut buf = [0u8; 256];
    loop {
        device.write(&[0x00, command])?;
        let resend = Instant::now() + ms(100);
        loop {
            let left = resend.saturating_duration_since(Instant::now());
            let len = device.read(&mut buf, left)?;
            match &buf[..len] {
                [0x40, 0xFF, ..] => return Ok(None),
                reply if len >= min_len && reply[0] == command => return Ok(Some(reply.to_vec())),
                _ if left.is_zero() => break,
                _ => {}
            }
        }
        if Instant::now() >= deadline {
            return Err(no_answer());
        }
    }
}

fn aerox(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let (receiver, name) = match info.pid {
        0x1838 | 0x183A => (0x1838, "SteelSeries Aerox 3 Wireless"),
        0x1840 | 0x1842 => (0x1840, "SteelSeries Prime Wireless"),
        0x1848 | 0x184A => (0x1848, "SteelSeries Prime Mini Wireless"),
        0x1852 | 0x1854 => (0x1852, "SteelSeries Aerox 5 Wireless"),
        0x1858 | 0x185A => (0x1858, "SteelSeries Aerox 9 Wireless"),
        0x185C | 0x185E => (0x185C, "SteelSeries Aerox 5 Wireless Destiny 2 Lightfall Edition"),
        0x1860 => (0x1860, "SteelSeries Aerox 5 Wireless Diablo IV Edition"),
        0x1874 => (0x1874, "SteelSeries Aerox 9 Wireless WOW Edition"),
        0x1878 | 0x187A => (0x1878, "SteelSeries Aerox 3 Wireless CS2 Dragon Lore Edition"),
        _ => (0x1890, "SteelSeries Aerox 3 Wireless Gen 2"),
    };
    let wired = info.pid != receiver;
    let percentages = receiver == 0x1890;
    let command = if wired { 0x92 } else { 0xD2 };
    let reply = ask_until_echo(device, command, if percentages { 3 } else { 2 })?;
    let reading = match reply.as_deref() {
        None => BatteryReading::missing(Outcome::Asleep),
        Some(reply) if percentages => gen_2(reply[1], reply[2], wired).ok_or_else(no_answer)?,
        Some(reply) => in_steps(reply[1]),
    };
    Ok(mouse(name, receiver, wired, reading))
}

/// `level / 5 + 1`, with bit 7 set while charging. 0 is a mouse that is off or asleep.
fn in_steps(value: u8) -> BatteryReading {
    match value & 0x7F {
        0 => BatteryReading::missing(Outcome::Asleep),
        step @ 1..=21 => BatteryReading::fresh(Some((step - 1) * 5), Some(value & 0x80 != 0)),
        _ => BatteryReading::fresh(None, None),
    }
}

/// State 1 is charging and 2 is charged on the cable. Level 0xFF is not measured yet.
fn gen_2(state: u8, level: u8, wired: bool) -> Option<BatteryReading> {
    match (state, level) {
        (0, 0) if !wired => Some(BatteryReading::missing(Outcome::Asleep)),
        (0..=2, _) => Some(BatteryReading::fresh(percent(level), Some(state == 1))),
        _ => None,
    }
}

fn rival(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let reply = query(device, &[0x00, 0xAA, 0x01], ms(300), |r| r.len() >= 3)?;
    let reply = reply.ok_or_else(no_answer)?;
    let (unit, name) = match info.pid {
        0x1726 | 0x172B => (0x1726, "SteelSeries Rival 650 Wireless"),
        0x1872 => (0x1872, "SteelSeries Rival 3 Wireless Gen 2"),
        _ => (0x1830, "SteelSeries Rival 3 Wireless"),
    };
    let reading = BatteryReading::fresh(percent(reply[0]), Some(reply[2] != 0));
    Ok(mouse(name, unit, info.pid == 0x172B, reading))
}

fn rival_pro(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let accept = |r: &[u8]| matches!(r, [0x92, 0x00, 0..=100, ..]);
    let reply = query(device, &[0x00, 0x92], ms(500), accept)?.ok_or_else(no_answer)?;
    let reading = BatteryReading::fresh(Some(reply[2]), None);
    Ok(mouse("SteelSeries Rival Pro", 0x1880, false, reading))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Fake, hid, report};

    fn poll(info: HidInfo, request: &'static [u8], reply: &[u8]) -> Result<Vec<Found>> {
        let reply = reply.to_vec();
        Fake::new(move |_, r| {
            assert_eq!(r, request);
            Some(if reply.is_empty() { vec![] } else { vec![reply.clone()] })
        })
        .poll(&[info])
    }

    fn at(pid: u16, interface: i32) -> HidInfo {
        HidInfo { interface, ..hid(VID, pid, (0xFFC0, 1), (65, 65, 0)) }
    }

    fn aerox(pid: u16, state: &[u8]) -> Result<Vec<Found>> {
        let wired = !matches!(pid, 0x1838 | 0x1890);
        let command = if wired { 0x92 } else { 0xD2 };
        let reply = [&[command], state].concat();
        let request: &[u8] = if wired { &[0, 0x92] } else { &[0, 0xD2] };
        poll(at(pid, 3), request, &reply)
    }

    #[test]
    fn reads_mice_that_report_in_steps() {
        let level = |state: &[u8]| aerox(0x1838, state).unwrap()[0].reading;
        let fresh = |percent, charging| BatteryReading::fresh(Some(percent), Some(charging));
        assert_eq!(level(&[0x01]), fresh(0, false));
        assert_eq!(level(&[0x15]), fresh(100, false));
        assert_eq!(level(&[0x0A, 0x00, 0x34, 0x2E, 0x31]), fresh(45, false));
        assert_eq!(level(&[0x8B, 0x00, 0x34, 0x2E, 0x31]), fresh(50, true));
        for unknown in [0xFF, 0x7F, 0x16, 0x96] {
            assert_eq!(level(&[unknown]).percent, None);
        }
        assert_eq!(level(&[0x00]).outcome, Outcome::Asleep);
        assert_eq!(level(&[0x80]).outcome, Outcome::Asleep);
        let (cable, receiver) =
            (&aerox(0x183A, &[1]).unwrap()[0], &aerox(0x1838, &[1]).unwrap()[0]);
        assert_eq!(cable.unit, receiver.unit);
        assert_eq!((cable.link, receiver.link), (Link::Usb, Link::Receiver));
    }

    #[test]
    fn reads_mice_that_report_percentages() {
        let level = |state: &[u8]| aerox(0x1890, state).unwrap()[0].reading;
        assert_eq!(level(&[0x00, 0x61, 0]), BatteryReading::fresh(Some(97), Some(false)));
        assert_eq!(level(&[0x01, 0x56, 0]), BatteryReading::fresh(Some(86), Some(true)));
        assert_eq!(level(&[0x00, 0xFF, 0]).percent, None);
        assert_eq!(level(&[0x00, 0x65, 0]).percent, None);
        assert_eq!(level(&[0x00, 0x00, 0]).outcome, Outcome::Asleep);
        assert_eq!(aerox(0x1892, &[0, 0, 0]).unwrap()[0].reading.outcome, Outcome::Fresh);
        assert!(aerox(0x1890, &[0x12, 0, 0]).is_err(), "not a state of this layout");
        assert!(aerox(0x1890, &[0x01]).is_err(), "too short");
    }

    #[test]
    fn repeats_a_request_that_another_program_displaced() {
        let count = std::cell::Cell::new(0);
        let fake = Fake::new(move |_, _| {
            count.set(count.get() + 1);
            Some(vec![if count.get() < 3 { vec![0x11, 0x00] } else { vec![0xD2, 0x0A] }])
        });
        assert_eq!(fake.poll(&[at(0x1838, 3)]).unwrap()[0].reading.percent, Some(45));
        let off = poll(at(0x1838, 3), &[0, 0xD2], &[0x40, 0xFF, 0x31]).unwrap();
        assert_eq!(off[0].reading.outcome, Outcome::Asleep);
        assert!(poll(at(0x1838, 3), &[0, 0xD2], &[]).is_err());
    }

    #[test]
    fn reads_the_nova_pro_base_station() {
        let level = |step: u8, state: u8| {
            let mut reply = report(64, &[0x06, 0xB0]);
            (reply[6], reply[15]) = (step, state);
            poll(at(0x225D, 4), &[0x06, 0xB0], &reply).unwrap()[0].reading
        };
        assert_eq!(level(4, 0x08), BatteryReading::fresh(Some(50), Some(false)));
        assert_eq!(level(8, 0x02), BatteryReading::fresh(Some(100), Some(true)));
        assert_eq!(level(9, 0x08).percent, None);
        assert_eq!(level(4, 0x01), OFFLINE);
        assert!(poll(at(0x225D, 4), &[0x06, 0xB0], &[0x06, 0xB0]).is_err(), "too short");
        assert!(poll(at(0x225D, 3), &[0x06, 0xB0], &[]).is_err());
    }

    #[test]
    fn reads_each_nova_layout() {
        let nova = |pid, reply: &[u8]| {
            poll(at(pid, 3), &[0x00, 0xB0], &report(64, reply)).unwrap().remove(0)
        };
        let five = nova(0x2232, &[0xB0, 0x03, 0, 73, 0]);
        assert_eq!(five.name.as_deref(), Some("SteelSeries Arctis Nova 5"));
        assert_eq!(five.reading, BatteryReading::fresh(Some(73), Some(false)));
        assert_eq!(nova(0x2253, &[0xB0, 0x02, 0, 73, 0]).reading, OFFLINE);

        let seven = nova(0x2202, &[0xB0, 0, 3, 1]);
        assert_eq!(seven.reading, BatteryReading::fresh(Some(75), Some(true)));
        assert!(seven.coarse);
        assert_eq!(nova(0x22A1, &[0xB0, 0, 88, 3]).reading.percent, Some(88));
        assert_eq!(nova(0x22A1, &[0xB0, 0, 88, 0]).reading, OFFLINE);

        assert_eq!(nova(0x230A, &[0xB0, 0, 0, 3, 3, 80, 64]).reading.percent, Some(64));
        assert_eq!(nova(0x230A, &[0xB0, 0, 0, 3, 1, 80, 64]).reading.percent, Some(80));
        assert_eq!(nova(0x230A, &[0xB0, 0, 0, 1, 1, 80, 64]).reading, OFFLINE);
    }
}
