//! HyperX wireless headsets and mice, by HP and by Kingston.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/hyperx.md`.

use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::query::{Model, interpolate, ms, no_answer, percent, query};
use crate::{Driver, Found};

const HP: u16 = 0x03F0;
const KINGSTON: u16 = 0x0951;

pub struct HyperX;

impl Driver for HyperX {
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

/// The Cloud Stinger 2 Wireless (03F0:0D93) is missing on purpose: queries can make its receiver
/// drop the headset.
const MODELS: &[Model] = &[
    Model {
        vid: HP,
        pids: &[0x05B7, 0x0AC1, 0x0C9D, 0x0FCC],
        accept: |i| (i.sizes.input, i.sizes.output) == (62, 62),
        read: cloud_3,
    },
    Model {
        vid: HP,
        pids: &[0x069F, 0x0795, 0x0995],
        accept: |i| i.usage_page >= 0xFF00 && i.sizes.input >= 62 && i.sizes.output >= 62,
        read: cloud_3,
    },
    Model {
        vid: HP,
        pids: &[0x02CC, 0x03C6, 0x06BE],
        accept: |i| (i.sizes.input, i.sizes.output) == (64, 64),
        read: cloud_3_s,
    },
    Model {
        vid: HP,
        pids: &[0x018B, 0x0696, 0x0C8C],
        accept: |i| (i.usage_page, i.usage) == (0xFF90, 0x0303),
        read: cloud_2,
    },
    Model { vid: KINGSTON, pids: &[0x1718], accept: |i| i.sizes.output == 62, read: old_cloud_2 },
    Model {
        vid: KINGSTON,
        pids: &[0x16EA, 0x16EB],
        accept: |i| {
            (i.usage_page, i.usage) == (0xFF13, 0x0001)
                && (i.sizes.input, i.sizes.output) == (62, 62)
        },
        read: old_cloud_2,
    },
    Model { vid: HP, pids: &[0x098D], accept: vendor_page, read: cloud_alpha },
    Model {
        vid: HP,
        pids: &[0x08BE],
        accept: |i| (i.usage_page, i.usage) == (0xFF13, 0xFF00),
        read: cloud_alpha_2,
    },
    Model {
        vid: KINGSTON,
        pids: &[0x16C4, 0x1723, 0x1749],
        accept: vendor_page,
        read: cloud_flight,
    },
    Model { vid: HP, pids: &[0x0E90], accept: vendor_page, read: cloud_flight },
    Model { vid: HP, pids: &[0x0A8E, 0x0A93, 0x0B93], accept: stinger_page, read: stinger_core },
    Model {
        vid: KINGSTON,
        pids: &[0x170B, 0x1713, 0x173F],
        accept: stinger_page,
        read: stinger_core,
    },
    Model {
        vid: HP,
        pids: &[0x028E, 0x048E],
        accept: |i| {
            (i.usage_page, i.usage) == (0xFF00, 0x0001)
                && i.sizes.input >= 65
                && i.sizes.output >= 65
        },
        read: haste,
    },
    Model {
        vid: HP,
        pids: &[0x06BF, 0x0AB5, HASTE_2_CABLE, 0x0DA0, HASTE_2],
        accept: |i| i.usage_page >= 0xFF00 && i.sizes.input >= 8 && i.sizes.output >= 2,
        read: haste_2,
    },
    Model {
        vid: HP,
        pids: &[0x0CBD],
        accept: |i| {
            (i.usage_page, i.usage) == (0xFF00, 0x0001)
                && (i.sizes.input, i.sizes.output) == (64, 64)
        },
        read: haste_2,
    },
    Model {
        vid: KINGSTON,
        pids: &[0x16E1],
        accept: |i| i.usage_page == 0xFF00 && i.sizes.input >= 6 && i.sizes.output >= 2,
        read: dart,
    },
];

fn vendor_page(info: &HidInfo) -> bool {
    info.usage_page >= 0xFF00 && info.sizes.output >= 3
}

fn stinger_page(info: &HidInfo) -> bool {
    (info.usage_page, info.usage) == (0xFF00, 0x0001) && info.sizes.feature >= 32
}

const OFFLINE: BatteryReading =
    BatteryReading { outcome: Outcome::Offline, percent: None, charging: None };

fn headset(name: &str, reading: BatteryReading) -> Result<Vec<Found>> {
    Ok(vec![Found::new(name, DeviceKind::Headset, Link::Receiver, reading)])
}

/// Turns the answers of a linked device into a reading. A lost one is retried by the agent.
fn linked(level: Option<Option<u8>>, charging: Option<bool>) -> BatteryReading {
    match level {
        Some(percent) => BatteryReading::fresh(percent, charging),
        None => BatteryReading::missing(Outcome::NoResponse),
    }
}

/// `66 <command>`: 82 link, 89 `[4]` level, 8A charging.
fn cloud_3(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let ask = |command| {
        query(device, &[0x66, command], ms(800), |r| r.len() >= 5 && r[..2] == [0x66, command])
    };
    let on = ask(0x82)?.ok_or_else(no_answer)?[2] != 0;
    let reading = if on {
        let charging = ask(0x8A)?.map(|r| r[2] == 1);
        linked(ask(0x89)?.map(|r| percent(r[4])), charging)
    } else {
        OFFLINE
    };
    let core = matches!(info.pid, 0x069F | 0x0795 | 0x0995);
    let name = match info.pid {
        _ if core => "HyperX Cloud II Core Wireless",
        0x0AC1 => "HyperX Cloud Flight 2 Wireless",
        _ => "HyperX Cloud III Wireless",
    };
    let mut found = headset(name, reading)?;
    if core {
        // The headset shows a second product id at times, for example while it charges.
        found[0].unit = Some("hyperx:cloud-2-core".into());
    }
    Ok(found)
}

/// `0C 02 03 01 00 <command>`: `[6]` has the value, FF when invalid.
fn cloud_3_s(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let ask = |command| {
        let request = [0x0C, 0x02, 0x03, 0x01, 0x00, command];
        let accept = |r: &[u8]| r.len() >= 7 && r[0] == 0x0C && r[5] == command && r[6] != 0xFF;
        Ok::<_, anyhow::Error>(query(device, &request, ms(1000), accept)?.map(|r| r[6]))
    };
    let reading = if ask(0x02)?.ok_or_else(no_answer)? == 2 {
        let level = ask(0x06)?.map(percent);
        linked(level, ask(0x48)?.map(|state| state == 1))
    } else {
        OFFLINE
    };
    let name = if info.pid == 0x03C6 {
        "HyperX Cloud Stinger 3 Wireless"
    } else {
        "HyperX Cloud III S Wireless"
    };
    headset(name, reading)
}

/// `06 FF BB <command>`: 02 `[7]` level, 03 `[4]` charging.
fn cloud_2(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let ask = |command| {
        let request = [0x06, 0xFF, 0xBB, command];
        query(device, &request, ms(1000), |r| r.len() >= 8 && r[..4] == request)
    };
    let level = ask(0x02)?.ok_or_else(no_answer)?[7];
    let level = percent(level).ok_or_else(no_answer)?;
    let charging = ask(0x03)?.map(|r| r[4] == 1);
    headset("HyperX Cloud II Wireless", BatteryReading::fresh(Some(level), charging))
}

/// The same commands in a longer frame, answered by `0B _ BB <command>`.
fn old_cloud_2(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let flight_s = info.pid != 0x1718;
    let ask = |command| {
        let request = [
            0x06, 0x00, 0x02, 0x00, 0x9A, 0x00, 0x00, 0x68, 0x4A, 0x8E, 0x0A, 0x00, 0x00, 0x00,
            0xBB, command, 0x00,
        ];
        query(device, &request, ms(1000), |r| {
            r.len() >= 8 && (r[0], r[2], r[3]) == (0x0B, 0xBB, command)
        })
    };
    if !flight_s {
        // This receiver drops the request unless report 6 was read first.
        let mut report = vec![0; usize::from(info.sizes.input)];
        report[0] = 0x06;
        let _ = device.get_input(&mut report);
    }
    let level = ask(0x02)?.ok_or_else(no_answer)?[7];
    let level = percent(level).ok_or_else(no_answer)?;
    // It also takes a single request per connection, so its charging state stays unknown.
    let charging = if flight_s { ask(0x03)?.map(|r| r[4] == 1) } else { None };
    let name = if flight_s { "HyperX Cloud Flight S" } else { "HyperX Cloud II Wireless" };
    headset(name, BatteryReading::fresh(Some(level), charging))
}

/// `21 BB <command>`: 03 off when `[3]` is 1, 0B `[3]` level, 0C charging.
fn cloud_alpha(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let ask = |command| {
        let accept = |r: &[u8]| r.len() >= 4 && (r[0], r[2]) == (0x21, command);
        let reply = query(device, &[0x21, 0xBB, command], ms(1000), accept)?;
        Ok::<_, anyhow::Error>(reply.map(|r| r[3]))
    };
    let reading = if ask(0x03)?.ok_or_else(no_answer)? == 1 {
        OFFLINE
    } else {
        let charging = ask(0x0C)?.map(|state| state == 1);
        linked(ask(0x0B)?.map(percent), charging)
    };
    headset("HyperX Cloud Alpha Wireless", reading)
}

/// `<command> <sub>`, answered by `<command + 1> <sub>`: 52 01 `[2]` link, 50 02 battery.
fn universal(device: &dyn HidDevice, command: u8, sub: u8) -> Result<Option<Vec<u8>>> {
    query(device, &[command, sub], ms(1000), |r| r.len() >= 8 && r[..2] == [command + 1, sub])
}

fn cloud_alpha_2(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let reading = if universal(device, 0x52, 0x01)?.ok_or_else(no_answer)?[2] == 0 {
        OFFLINE
    } else {
        let reply = universal(device, 0x50, 0x02)?;
        let charging = reply.as_ref().map(|r| r[3] == 1);
        linked(reply.map(|r| percent(r[2])), charging)
    };
    headset("HyperX Cloud Alpha 2 Wireless", reading)
}

/// `21 FF 05`: `[3..5]` has the voltage, which jumps while charging.
fn cloud_flight(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    // Below this a cell is dead, so the report is about something else.
    let accept = |r: &[u8]| r.len() >= 5 && u16::from_be_bytes([r[3], r[4]]) >= 2500;
    let reply = query(device, &[0x21, 0xFF, 0x05], ms(1000), accept)?.ok_or_else(no_answer)?;
    let reading = cloud_flight_level(u16::from_be_bytes([reply[3], reply[4]]));
    let mut found = headset("HyperX Cloud Flight", reading)?;
    found[0].coarse = true;
    Ok(found)
}

fn cloud_flight_level(millivolts: u16) -> BatteryReading {
    let v = f64::from(millivolts);
    let percent = match millivolts {
        0x100C.. => return BatteryReading::fresh(None, Some(true)),
        3976.. => 100.0,
        3649.. => {
            0.00000002547505 * v.powi(4) - 0.0003900299 * v.powi(3) + 2.238321 * v.powi(2)
                - 5706.256 * v
                + 5452299.0
        }
        _ => 0.00125 * v,
    };
    BatteryReading::fresh(Some(percent.round().clamp(0.0, 100.0) as u8), Some(false))
}

const STINGER_LINK: [u8; 20] = [
    0xFF, 0x07, 0x00, 0xFD, 0x04, 0x00, 0x00, 0x02, 0x82, 0x03, 0x05, 0x29, 0x0F, 0x00, 0x00, 0x03,
    0x68, 0x10, 0x00, 0x00,
];
const STINGER_BATTERY: [u8; 12] =
    [0xFF, 0x07, 0x00, 0xFD, 0x04, 0x0C, 0xF1, 0x02, 0x01, 0x04, 0xF0, 0x0C];

const STINGER_CHARGING: [(u16, u8); 11] =
    in_tens([4130, 4090, 4050, 4000, 3967, 3946, 3930, 3916, 3871, 3831, 3400]);
const STINGER_DISCHARGING: [(u16, u8); 11] =
    in_tens([4121, 4042, 3954, 3905, 3838, 3785, 3763, 3738, 3700, 3651, 3517]);

/// Voltages at 100%, 90%, 80% and so on.
const fn in_tens(voltages: [u16; 11]) -> [(u16, u8); 11] {
    let mut curve = [(0, 0); 11];
    let mut i = 0;
    while i < 11 {
        curve[i] = (voltages[i], 100 - 10 * i as u8);
        i += 1;
    }
    curve
}

/// Feature reports. The receiver can repeat an old answer, so it is read until a new one comes.
fn stinger_core(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let exchange = |request: &[u8], fresh: fn(&[u8]) -> bool| -> Result<(Vec<u8>, bool)> {
        device.send_feature(request)?;
        let mut reply = vec![0; usize::from(info.sizes.feature)];
        for _ in 0..10 {
            sleep(ms(20));
            reply.fill(0);
            reply[0] = 0xFF;
            if device.get_feature(&mut reply)? < 13 {
                return Err(no_answer());
            }
            if fresh(&reply) {
                return Ok((reply, true));
            }
        }
        Ok((reply, false))
    };
    let (reply, fresh) =
        exchange(&STINGER_LINK, |r| r[1..3] != [0x01, 0x00] && r[1..3] != [0x12, 0x05])?;
    // Some receivers only ever send this header for the link.
    if !fresh && reply[1..3] != [0x01, 0x00] {
        return Err(no_answer());
    }
    let reading = if reply[11] != 1 {
        OFFLINE
    } else {
        let (reply, fresh) = exchange(&STINGER_BATTERY, |r| r[..3] == [0xFF, 0x12, 0x05])?;
        let millivolts = u16::from_le_bytes([reply[11], reply[12]]);
        match reply[9] {
            _ if !fresh => BatteryReading::missing(Outcome::NoResponse),
            0x03 => BatteryReading::fresh(
                Some(interpolate(millivolts, &STINGER_DISCHARGING)),
                Some(false),
            ),
            0x05 => {
                BatteryReading::fresh(Some(interpolate(millivolts, &STINGER_CHARGING)), Some(true))
            }
            0x06 => BatteryReading::fresh(Some(100), Some(false)),
            _ => BatteryReading::fresh(None, None),
        }
    };
    let name = match info.pid {
        0x173F => "HyperX Cloud Core Wireless",
        0x0A8E => "HyperX Cloud Stinger Core Wireless DTS",
        _ => "HyperX Cloud Stinger Core Wireless",
    };
    let mut found = headset(name, reading)?;
    found[0].coarse = true;
    Ok(found)
}

fn mouse(name: &str, link: Link, reading: BatteryReading) -> Found {
    Found::new(name, DeviceKind::Mouse, link, reading)
}

/// `51`: `[4]` level, `[5]` 1 charging, 2 full. On the cable the level is often missing.
fn haste(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    let accept = |r: &[u8]| r.len() >= 6 && r[0] == 0x51;
    let reply = query(device, &[0x00, 0x51], ms(800), accept)?.ok_or_else(no_answer)?;
    let reading = match reply[4] {
        level @ 1..=100 => BatteryReading::fresh(Some(level), Some(reply[5] == 1)),
        _ => BatteryReading::fresh(None, None),
    };
    let link = if info.pid == 0x028E { Link::Receiver } else { Link::Usb };
    let found = mouse("HyperX Pulsefire Haste Wireless", link, reading);
    Ok(vec![Found { unit: Some("hyperx:haste".into()), ..found }])
}

const HASTE_2: u16 = 0x0F98;
const HASTE_2_CABLE: u16 = 0x0D97;
/// For about 5 s after it powers on this mouse reports 40%, whatever its level is.
const HASTE_2_SETTLE: Duration = ms(6000);

/// Since when the mouse is linked. One that was already on when the agent started has settled.
#[derive(Clone, Copy)]
enum LinkUp {
    Unknown,
    Down,
    Since(Instant),
    Settled,
}

static HASTE_2_LINK: Mutex<LinkUp> = Mutex::new(LinkUp::Unknown);

fn haste_2(device: &dyn HidDevice, info: &HidInfo) -> Result<Vec<Found>> {
    haste_2_with(device, info, &HASTE_2_LINK)
}

fn haste_2_with(
    device: &dyn HidDevice,
    info: &HidInfo,
    link_up: &Mutex<LinkUp>,
) -> Result<Vec<Found>> {
    let wired = info.pid == HASTE_2_CABLE;
    // The link answer can drown in other traffic, so a missing one is not final.
    let link = universal(device, 0x52, 0x01)?;
    let connected = wired || link.as_ref().is_none_or(|r| r[2] != 0);
    let battery = if connected { haste_2_battery(device)? } else { None };
    if link.is_none() && battery.is_none() {
        return Err(no_answer());
    }
    let settled = {
        let mut state = link_up.lock().unwrap_or_else(|e| e.into_inner());
        *state = match *state {
            _ if !connected => LinkUp::Down,
            LinkUp::Unknown => LinkUp::Settled,
            LinkUp::Down => LinkUp::Since(Instant::now()),
            LinkUp::Since(at) if at.elapsed() >= HASTE_2_SETTLE => LinkUp::Settled,
            state => state,
        };
        matches!(*state, LinkUp::Settled)
    };
    let reading = match battery {
        _ if !connected => OFFLINE,
        Some(r) if settled => BatteryReading::fresh(percent(r[2]), Some(r[3] == 1)),
        _ => BatteryReading::missing(Outcome::NoResponse),
    };
    let name = match info.pid {
        0x06BF => "HyperX Pulsefire Saga Pro",
        0x0AB5 => "HyperX Pulsefire Haste 2 Core Wireless",
        0x0CBD => "HyperX Pulsefire Haste 2 Pro",
        0x0DA0 => "HyperX Pulsefire Haste 2 Mini",
        _ => "HyperX Pulsefire Haste 2 Wireless",
    };
    let mut found = mouse(name, if wired { Link::Usb } else { Link::Receiver }, reading);
    if matches!(info.pid, HASTE_2 | HASTE_2_CABLE) {
        found.unit = Some("hyperx:haste-2".into());
    }
    Ok(vec![found])
}

/// While the mouse wakes, the receiver answers `FF` and forgets the request.
fn haste_2_battery(device: &dyn HidDevice) -> Result<Option<Vec<u8>>> {
    for _ in 0..4 {
        let accept =
            |r: &[u8]| r[0] == 0xFF || r.len() >= 8 && r[..2] == [0x51, 0x02] && r[2] <= 100;
        match query(device, &[0x50, 0x02], ms(1000), accept)? {
            Some(reply) if reply[0] == 0xFF => sleep(ms(30)),
            reply => return Ok(reply),
        }
    }
    Ok(None)
}

/// `51`, answered by `51 00 00 03 <level> <charging>`. Other answers carry no level.
fn dart(device: &dyn HidDevice, _: &HidInfo) -> Result<Vec<Found>> {
    let accept = |r: &[u8]| r.len() >= 6 && r[0] == 0x51;
    let reply = query(device, &[0x00, 0x51], ms(1000), accept)?.ok_or_else(no_answer)?;
    let reading = match reply[1..6] {
        [0, 0, 3, level @ 0..=100, state] => BatteryReading::fresh(Some(level), Some(state == 1)),
        _ => BatteryReading::missing(Outcome::Asleep),
    };
    Ok(vec![mouse("HyperX Pulsefire Dart", Link::Receiver, reading)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Fake, hid, report};

    /// Pairs of a request and the reports it causes.
    type Script = Vec<(Vec<u8>, Vec<Vec<u8>>)>;

    fn device(script: Script) -> Fake {
        Fake::new(move |_, r| {
            let step = script.iter().find(|(request, _)| r.starts_with(request));
            Some(step.unwrap_or_else(|| panic!("unexpected request {r:02x?}")).1.clone())
        })
    }

    fn reading(info: HidInfo, script: Script) -> Result<BatteryReading> {
        Ok(device(script).poll(&[info])?[0].reading)
    }

    fn flight_s() -> HidInfo {
        hid(KINGSTON, 0x16EA, (0xFF13, 1), (62, 62, 0))
    }

    const OLD_FRAME: [u8; 15] =
        [0x06, 0, 0x02, 0, 0x9A, 0, 0, 0x68, 0x4A, 0x8E, 0x0A, 0, 0, 0, 0xBB];

    fn old(command: u8, reply: Vec<u8>) -> (Vec<u8>, Vec<Vec<u8>>) {
        ([&OLD_FRAME[..], &[command]].concat(), vec![reply])
    }

    #[test]
    fn reads_the_cloud_flight_s_and_skips_other_answers() {
        let level = |percent| report(62, &[0x0B, 0, 0xBB, 0x02, 0, 0, 0, percent]);
        let charging = report(62, &[0x0B, 0, 0xBB, 0x03, 1]);
        let mut busy = old(0x02, charging.clone());
        busy.1.push(level(65));
        assert_eq!(
            reading(flight_s(), vec![busy, old(0x03, charging)]).unwrap(),
            BatteryReading::fresh(Some(65), Some(true))
        );
        assert!(reading(flight_s(), vec![old(0x02, level(101))]).is_err());
        // The Cloud II receiver takes one request only: a second one would panic here.
        let cloud_2 = hid(KINGSTON, 0x1718, (0xFF13, 1), (62, 62, 0));
        assert_eq!(
            reading(cloud_2, vec![old(0x02, level(52))]).unwrap(),
            BatteryReading::fresh(Some(52), None)
        );
    }

    #[test]
    fn asks_nothing_more_when_the_headset_is_off() {
        let cloud_3 = || hid(HP, 0x0C9D, (0xFF13, 1), (62, 62, 0));
        let link = |on| (vec![0x66, 0x82], vec![report(62, &[0x66, 0x82, on])]);
        assert_eq!(reading(cloud_3(), vec![link(0)]).unwrap(), OFFLINE);
        let on = vec![
            link(1),
            (vec![0x66, 0x8A], vec![report(62, &[0x66, 0x8A, 0])]),
            (vec![0x66, 0x89], vec![report(62, &[0x66, 0x89, 0x0F, 0xA0, 81])]),
        ];
        assert_eq!(reading(cloud_3(), on).unwrap(), BatteryReading::fresh(Some(81), Some(false)));

        let cloud_3_s = hid(HP, 0x06BE, (0x01C0, 1), (64, 64, 0));
        let head = [0x0C, 0x02, 0x03, 0x01, 0x00, 0x02];
        let off = vec![(head.to_vec(), vec![report(64, &[&head[..], &[1]].concat())])];
        assert_eq!(reading(cloud_3_s, off).unwrap(), OFFLINE);
    }

    #[test]
    fn reads_the_dart_only_from_the_documented_layout() {
        let dart = |reply: &[u8]| {
            let info = hid(KINGSTON, 0x16E1, (0xFF00, 1), (65, 65, 65));
            reading(info, vec![(vec![0x00, 0x51], vec![report(64, reply)])]).unwrap()
        };
        assert_eq!(dart(&[0x51, 0, 0, 3, 69, 1]), BatteryReading::fresh(Some(69), Some(true)));
        assert_eq!(dart(&[0x51, 0, 0x02, 0xEC, 0x05, 0]).outcome, Outcome::Asleep);
        assert_eq!(dart(&[0x51, 0, 0, 3, 101, 0]).outcome, Outcome::Asleep);
    }

    #[test]
    fn haste_2_distrusts_the_level_right_after_the_link_comes_up() {
        let poll = |link_up: &Mutex<LinkUp>, connected| {
            let info = hid(HP, HASTE_2, (0xFF00, 1), (64, 64, 0));
            let noise = report(64, &[0x44, 1]);
            let fake = device(vec![
                (vec![0x52, 0x01], vec![noise.clone(), report(64, &[0x53, 0x01, connected])]),
                (vec![0x50, 0x02], vec![noise, report(64, &[0x51, 0x02, 40, 0])]),
            ]);
            let device = fake.open(&info).unwrap();
            haste_2_with(&*device, &info, link_up).unwrap()[0].reading
        };
        let known = BatteryReading::fresh(Some(40), Some(false));
        let state = Mutex::new(LinkUp::Unknown);
        assert_eq!(poll(&state, 1), known, "already on when the agent started");
        assert_eq!(poll(&state, 0), OFFLINE);
        assert_eq!(poll(&state, 1).outcome, Outcome::NoResponse);
        sleep(HASTE_2_SETTLE);
        assert_eq!(poll(&state, 1), known);
    }

    #[test]
    fn haste_2_asks_again_while_the_mouse_wakes() {
        let count = std::cell::Cell::new(0);
        let fake = Fake::new(move |_, r| {
            count.set(count.get() + 1);
            assert_eq!(r, [0x50, 0x02]);
            Some(vec![match count.get() {
                1 | 2 => report(64, &[0xFF, 0]),
                _ => report(64, &[0x51, 0x02, 66]),
            }])
        });
        let device = fake.open(&HidInfo::default()).unwrap();
        assert_eq!(haste_2_battery(&*device).unwrap().unwrap()[2], 66);
    }

    #[test]
    fn stinger_core_waits_for_a_new_answer() {
        let poll = |link: u8, state: u8, millivolts: u16| {
            let info = hid(HP, 0x0A93, (0xFF00, 1), (0, 0, 64));
            let stale = report(64, &[0xFF, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0x0E]);
            let mut on = report(64, &[0xFF, 0x0C, 0x05]);
            on[11] = link;
            let mut battery = report(64, &[0xFF, 0x12, 0x05]);
            battery[9] = state;
            battery[11..13].copy_from_slice(&millivolts.to_le_bytes());
            let script = vec![
                (STINGER_LINK.to_vec(), vec![stale.clone(), on]),
                (STINGER_BATTERY.to_vec(), vec![stale, battery]),
            ];
            reading(info, script).unwrap()
        };
        assert_eq!(poll(1, 0x03, 3785), BatteryReading::fresh(Some(50), Some(false)));
        assert_eq!(poll(1, 0x05, 3946), BatteryReading::fresh(Some(50), Some(true)));
        assert_eq!(poll(1, 0x06, 0), BatteryReading::fresh(Some(100), Some(false)));
        assert_eq!(poll(1, 0x7F, 3785).percent, None);
        assert_eq!(poll(3, 0, 0), OFFLINE);
    }

    #[test]
    fn follows_the_cloud_flight_voltage() {
        assert_eq!(cloud_flight_level(4200), BatteryReading::fresh(None, Some(true)));
        assert_eq!(cloud_flight_level(3980).percent, Some(100));
        assert_eq!(cloud_flight_level(3600).percent, Some(5));
        let levels = [3700, 3750, 3800, 3900].map(|mv| cloud_flight_level(mv).percent.unwrap());
        assert!(levels.is_sorted(), "{levels:?}");
    }

    #[test]
    fn leaves_the_stinger_2_alone() {
        let info = hid(HP, 0x0D93, (0xFF90, 0x0303), (64, 64, 0));
        assert!(!HyperX.matches(&info, std::slice::from_ref(&info)));
    }
}
