//! Logitech HID++: Unifying, Bolt, Lightspeed and Nano receivers, cabled and Bluetooth devices.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/logitech.md`.
//!
//! Message: `[0x10 short | 0x11 long][device][feature index][function << 4 | software id][...]`.
//! Devices describe their own features, so there is no table of models.

use std::cell::Cell;
use std::time::Instant;

use anyhow::Result;
use hub_core::{BatteryReading, Bus, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::query::{drain, interpolate, ms, no_answer, percent};
use crate::{Driver, Found, catalog};

const VID: u16 = 0x046D;
/// Marks our requests; answers to G HUB and Options+ carry another id.
const SOFTWARE_ID: u8 = 0x0D;
/// Addresses the device itself instead of one paired to a receiver.
const DIRECT: u8 = 0xFF;
/// A receiver that relays one mouse and answers the first ping for itself.
const PASSTHROUGH_DONGLE: u16 = 0xC54F;

const ERROR_INVALID_COMMAND: u8 = 0x01;
const ERROR_NO_LINK: u8 = 0x09;

/// These headsets speak other protocols that are not ported yet.
const OTHER_PROTOCOLS: [u16; 8] = [0x0ACB, 0x0AD8, 0x0ADF, 0x0AF7, 0x0B18, 0x0B21, 0x0B35, 0x0B39];

const LI_ION: [(u16, u8); 13] = [
    (4186, 100),
    (4067, 90),
    (3989, 80),
    (3922, 70),
    (3859, 60),
    (3811, 50),
    (3778, 40),
    (3751, 30),
    (3717, 20),
    (3671, 10),
    (3646, 5),
    (3579, 2),
    (3500, 0),
];

pub struct Logitech;

impl Driver for Logitech {
    fn matches(&self, info: &HidInfo, present: &[HidInfo]) -> bool {
        // Long messages are preferred, so their collection stands for the unit.
        let has_long = || present.iter().any(|i| is_long(i) && i.same_interface(info));
        is_long(info) || is_short(info) && !has_long()
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let open = |wanted: fn(&HidInfo) -> bool| {
            let found = present.iter().find(|i| wanted(i) && i.same_interface(info));
            found.map(|i| transport.open(i)).transpose()
        };
        let hidpp =
            Hidpp { short: open(is_short)?, long: open(is_long)?, unanswered: Cell::new(false) };
        read(&hidpp, info)
    }
}

fn speaks_hidpp(info: &HidInfo) -> bool {
    // Receivers in update mode use the ids AAxx and ABxx and must never get a query.
    info.vid == VID
        && !matches!(info.pid >> 8, 0xAA | 0xAB)
        && !OTHER_PROTOCOLS.contains(&info.pid)
        && !catalog::is_bootloader(&info.product)
}

/// Newer devices with their own collection numbers for the same messages.
fn has_new_collections(pid: u16) -> bool {
    matches!(pid, PASSTHROUGH_DONGLE | 0xC0A4 | 0xC0A9 | 0xC36D)
}

fn is_short(info: &HidInfo) -> bool {
    speaks_hidpp(info)
        && matches!(info.sizes.output, 0 | 7)
        && match (info.usage_page, info.usage) {
            (0xFF00, 0x0001) => true,
            (0xFF43, 0x0301) => has_new_collections(info.pid),
            _ => false,
        }
}

fn is_long(info: &HidInfo) -> bool {
    speaks_hidpp(info)
        && matches!(info.sizes.output, 0 | 20)
        && match (info.usage_page, info.usage) {
            (0xFF00, 0x0002) | (0xFF43, 0x0202) => true,
            (0xFF43, 0x0302) => has_new_collections(info.pid),
            _ => false,
        }
}

#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Params(Vec<u8>),
    Error(u8),
    Silence,
}

struct Hidpp {
    short: Option<Box<dyn HidDevice>>,
    long: Option<Box<dyn HidDevice>>,
    /// A request got no answer since this was last cleared.
    unanswered: Cell<bool>,
}

impl Hidpp {
    fn request(
        &self,
        head: [u8; 3],
        params: &[u8],
        short_only: bool,
        timeout: u64,
    ) -> Result<Reply> {
        let (device, id, len) = match (&self.long, &self.short) {
            (Some(long), _) if !short_only => (long, 0x11, 20),
            (_, Some(short)) => (short, 0x10, 7),
            _ => return Ok(Reply::Silence),
        };
        let mut message = [0u8; 20];
        message[0] = id;
        message[1..4].copy_from_slice(&head);
        message[4..4 + params.len()].copy_from_slice(params);

        // Receivers report errors on the short collection even for long requests.
        let devices = || [&self.long, &self.short].into_iter().flatten();
        for device in devices() {
            drain(&**device)?;
        }
        device.write(&message[..len])?;
        let deadline = Instant::now() + ms(timeout);
        let mut buf = [0u8; 64];
        loop {
            for device in devices() {
                loop {
                    let len = device.read(&mut buf, ms(15))?;
                    if len == 0 {
                        break;
                    }
                    if let Some(reply) = parse_reply(head, &buf[..len]) {
                        return Ok(reply);
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                }
            }
            if Instant::now() >= deadline {
                self.unanswered.set(true);
                return Ok(Reply::Silence);
            }
        }
    }

    fn ping(&self, device: u8, timeout: u64) -> Result<Reply> {
        self.request([device, 0x00, 0x10 | SOFTWARE_ID], &[0, 0, 0x5A], false, timeout)
    }

    fn call(&self, device: u8, feature: u8, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        let head = [device, feature, function << 4 | SOFTWARE_ID];
        Ok(match self.request(head, params, false, 500)? {
            Reply::Params(params) => params,
            _ => Vec::new(),
        })
    }

    /// Calls a function of a feature. Empty when the device lacks it or did not answer.
    fn feature(&self, device: u8, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        match self.call(device, 0x00, 0, &feature.to_be_bytes())?.first() {
            Some(&index) if index != 0 => self.call(device, index, function, params),
            _ => Ok(Vec::new()),
        }
    }
}

fn parse_reply(head: [u8; 3], report: &[u8]) -> Option<Reply> {
    match *report {
        [0x10 | 0x11, a, b, c, ref params @ ..] if [a, b, c] == head && params.len() >= 3 => {
            Some(Reply::Params(params.to_vec()))
        }
        [0x10 | 0x11, a, 0x8F | 0xFF, b, c, code, ..] if [a, b, c] == head => {
            Some(Reply::Error(code))
        }
        _ => None,
    }
}

fn read(hidpp: &Hidpp, info: &HidInfo) -> Result<Vec<Found>> {
    let bluetooth = info.bus == Bus::Bluetooth;
    let receiver = info.product.contains("Receiver");
    let answers_itself = || -> Result<bool> {
        let reply = hidpp.ping(DIRECT, 400)?;
        Ok(matches!(reply, Reply::Params(p) if p[0] >= 2))
    };
    let slots = if info.pid == PASSTHROUGH_DONGLE {
        1..=1
    } else if bluetooth || !receiver && answers_itself()? {
        DIRECT..=DIRECT
    } else {
        1..=6
    };
    // Keyboards on this receiver can need more than a second to wake. One retry per poll.
    let mut may_retry = info.pid == 0xC534;
    let mut list: Vec<Found> = Vec::new();
    let mut failure = None;
    let mut answered = false;
    for slot in slots {
        match read_slot(hidpp, info, slot, &mut may_retry) {
            Ok(Some(found)) => {
                // Some devices answer on every index.
                let known = |f: &Found| f.unit.is_some() && f.unit == found.unit;
                if !list.iter().any(known) {
                    list.push(found);
                }
            }
            Ok(None) => answered = true,
            Err(error) => failure = Some(error),
        }
    }
    match failure {
        Some(error) if list.is_empty() && !answered => Err(error),
        _ if list.is_empty() && !answered => Err(no_answer()),
        _ => Ok(list),
    }
}

/// `None` for an empty slot, and for a device without a battery.
fn read_slot(
    hidpp: &Hidpp,
    info: &HidInfo,
    slot: u8,
    may_retry: &mut bool,
) -> Result<Option<Found>> {
    let direct = slot == DIRECT;
    let link = match (direct, info.bus) {
        (true, Bus::Bluetooth) => Link::Bluetooth,
        (true, _) => Link::Usb,
        _ => Link::Receiver,
    };
    let mut found = Found {
        slot: slot.to_string(),
        unit: None,
        name: (direct && !info.product.is_empty()).then(|| info.product.clone()),
        kind: match info.pid {
            PASSTHROUGH_DONGLE => DeviceKind::Mouse,
            _ if direct => catalog::guess_kind(&info.product, &[]),
            _ => DeviceKind::Other,
        },
        link,
        reading: BatteryReading::missing(Outcome::Asleep),
        guess: None,
        coarse: false,
    };
    // Idle Bolt devices take up to 800 ms to wake; empty slots answer in about 20 ms.
    let timeout = if direct { 400 } else { 1000 };
    let mut reply = match hidpp.ping(slot, timeout) {
        // Windows keeps Bluetooth devices listed after they are gone.
        Err(_) if link == Link::Bluetooth => {
            found.reading = BatteryReading::missing(Outcome::Offline);
            return Ok(Some(found));
        }
        reply => reply?,
    };
    if reply == Reply::Silence && !direct && std::mem::take(may_retry) {
        reply = hidpp.ping(slot, timeout)?;
    }
    match reply {
        Reply::Silence => return Ok(Some(found)),
        Reply::Error(ERROR_NO_LINK) => {
            found.reading = BatteryReading::missing(Outcome::Offline);
            return Ok(Some(found));
        }
        Reply::Error(ERROR_INVALID_COMMAND) => {
            let Some((reading, coarse)) = old_battery(hidpp, slot)? else { return Ok(None) };
            found.name.get_or_insert_with(|| "Logitech wireless device".into());
            return Ok(Some(Found { reading, coarse, ..found }));
        }
        Reply::Params(version) if version[0] >= 2 => {}
        _ => return Ok(None),
    }

    hidpp.unanswered.set(false);
    describe(hidpp, slot, &mut found)?;
    let battery = battery(hidpp, slot, info.pid)?;
    let Some(battery) = battery else {
        if !hidpp.unanswered.get() {
            return Ok(None); // no battery
        }
        found.reading = BatteryReading::missing(Outcome::NoResponse);
        return Ok(Some(found));
    };
    found.reading = battery.reading;
    found.coarse = battery.coarse;
    // The unit id is the same through the receiver, the cable and Bluetooth.
    if let [_, a, b, c, d, ..] = hidpp.feature(slot, 0x0003, 0, &[])?[..]
        && [a, b, c, d] != [0; 4]
    {
        found.unit = Some(format!("logitech:{:08x}", u32::from_be_bytes([a, b, c, d])));
    }
    if battery.headset || found.kind == DeviceKind::Other && info.usage_page == 0xFF43 {
        found.kind = DeviceKind::Headset;
        if link == Link::Usb {
            found.link = Link::Receiver; // a headset's receiver answers in its place
        }
    }
    found.name.get_or_insert_with(|| "Logitech wireless device".into());
    Ok(Some(found))
}

/// Feature 0x0005: the name in pieces, and the type.
fn describe(hidpp: &Hidpp, slot: u8, found: &mut Found) -> Result<()> {
    let Some(&index) = hidpp.call(slot, 0x00, 0, &[0x00, 0x05])?.first().filter(|i| **i != 0)
    else {
        return Ok(());
    };
    let len = hidpp.call(slot, index, 0, &[])?.first().map_or(0, |len| usize::from(*len));
    let mut name = Vec::new();
    while name.len() < len {
        let piece = hidpp.call(slot, index, 1, &[name.len() as u8])?;
        let before = name.len();
        name.extend(piece.into_iter().take_while(|b| *b != 0).take(len - before));
        if name.len() == before {
            break;
        }
    }
    if !name.is_empty() {
        let name = String::from_utf8_lossy(&name);
        let complete = ["Logitech", "G ", "MX"].iter().any(|p| name.starts_with(p));
        found.name = Some(if complete { name.into() } else { format!("Logitech {name}") });
    }
    let kind = match hidpp.call(slot, index, 2, &[])?.first() {
        Some(0x00 | 0x02) => DeviceKind::Keyboard,
        Some(0x03..=0x05) => DeviceKind::Mouse,
        Some(0x08) => DeviceKind::Headset,
        Some(0x0B | 0x0C) => DeviceKind::Gamepad,
        _ => found.name.as_deref().map_or(DeviceKind::Other, |n| catalog::guess_kind(n, &[])),
    };
    if kind != DeviceKind::Other {
        found.kind = kind;
    }
    Ok(())
}

struct Battery {
    reading: BatteryReading,
    coarse: bool,
    headset: bool,
}

fn battery(hidpp: &Hidpp, slot: u8, pid: u16) -> Result<Option<Battery>> {
    let found = |(percent, charging, coarse), headset| {
        let reading = BatteryReading::fresh(percent, Some(charging));
        Ok(Some(Battery { reading, coarse, headset }))
    };
    if let [level, steps, state, ..] = hidpp.feature(slot, 0x1004, 1, &[])?[..] {
        return found(unified(level, steps, state), false);
    }
    if let [level, _, state, ..] = hidpp.feature(slot, 0x1000, 0, &[])?[..] {
        return found(level_status(level, state), false);
    }
    if let [high, low, flags, ..] = hidpp.feature(slot, 0x1001, 0, &[])?[..] {
        let millivolts = u16::from_be_bytes([high, low]);
        let percent = (millivolts > 0).then(|| interpolate(millivolts, &LI_ION));
        return found((percent, flags & 0x80 != 0, true), false);
    }
    if let [high, low, state, ..] = hidpp.feature(slot, 0x1F20, 0, &[])?[..] {
        let millivolts = u16::from_be_bytes([high, low]);
        let percent = (millivolts > 0).then(|| interpolate(millivolts, headset_curve(pid)));
        return found((percent, state == 0x03, true), true);
    }
    Ok(None)
}

/// Feature 0x1004. Devices without a measured level only set one of four steps.
fn unified(level: u8, steps: u8, state: u8) -> (Option<u8>, bool, bool) {
    let charging = matches!(state, 1 | 2);
    if (1..=100).contains(&level) {
        return (Some(level), charging, false);
    }
    let percent = match steps {
        s if s & 8 != 0 => Some(100),
        s if s & 4 != 0 => Some(60),
        s if s & 2 != 0 => Some(20),
        s if s & 1 != 0 => Some(5),
        _ => None,
    };
    (percent, charging, true)
}

/// Feature 0x1000. A device that answers is not at 0%: it sends 0 while it cannot measure.
fn level_status(level: u8, state: u8) -> (Option<u8>, bool, bool) {
    let percent = match (level, state) {
        (0, 3) => Some(100),
        (0, _) => None,
        _ => percent(level),
    };
    (percent, matches!(state, 1 | 2 | 4), false)
}

/// HID++ 1.0 registers: 0x0D has a percentage, 0x07 a level from 1 to 7.
fn old_battery(hidpp: &Hidpp, slot: u8) -> Result<Option<(BatteryReading, bool)>> {
    let register = |number| hidpp.request([slot, 0x81, number], &[], true, 500);
    let charging = |state: u8| Some((0x21..=0x26).contains(&state));
    if let Reply::Params(p) = register(0x0D)?
        && (1..=100).contains(&p[0])
    {
        return Ok(Some((BatteryReading::fresh(Some(p[0]), charging(p[2])), false)));
    }
    if let Reply::Params(p) = register(0x07)?
        && p[0] != 0
    {
        let percent = [5, 10, 20, 35, 50, 75, 100][usize::from(p[0].min(7)) - 1];
        return Ok(Some((BatteryReading::fresh(Some(percent), charging(p[1])), true)));
    }
    Ok(None)
}

fn headset_curve(pid: u16) -> &'static [(u16, u8)] {
    match pid {
        0x0A66 => &[(4200, 100), (3850, 50), (3790, 30), (3750, 20), (3680, 5), (3330, 0)],
        0x0AC4 => &[(4175, 100), (3817, 50), (3766, 30), (3730, 20), (3664, 5), (3310, 0)],
        0x0A5C | 0x0A89 | 0x0A5B | 0x0A87 | 0x0AFE => &[
            (4100, 100),
            (3950, 80),
            (3850, 60),
            (3750, 40),
            (3650, 20),
            (3500, 10),
            (3300, 5),
            (3150, 0),
        ],
        0x0AB5 => &G733,
        0x0AAA | 0x0ABA => &PRO_X,
        0x0AA7 | 0x0AFB => &[(4150, 100), (3830, 50), (3780, 30), (3740, 20), (3670, 5), (3320, 0)],
        _ => &[(4100, 100), (3850, 50), (3780, 30), (3730, 20), (3650, 5), (3300, 0)],
    }
}

const G733: [(u16, u8); 21] = in_fives([
    4175, 4127, 4086, 4054, 4001, 3968, 3944, 3914, 3875, 3840, 3818, 3800, 3783, 3771, 3759, 3744,
    3725, 3695, 3675, 3630, 3341,
]);

const PRO_X: [(u16, u8); 21] = in_fives([
    4102, 4046, 3993, 3950, 3915, 3877, 3838, 3809, 3789, 3772, 3758, 3747, 3736, 3722, 3707, 3687,
    3661, 3644, 3548, 3426, 3293,
]);

/// Voltages at 100%, 95%, 90% and so on.
const fn in_fives(voltages: [u16; 21]) -> [(u16, u8); 21] {
    let mut curve = [(0, 0); 21];
    let mut i = 0;
    while i < 21 {
        curve[i] = (voltages[i], 100 - 5 * i as u8);
        i += 1;
    }
    curve
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::testing::{Fake, hid};

    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        /// Misses the first ping.
        Waking,
        Awake,
        Silent,
        WriteFails,
        Unlinked,
        /// HID++ 1.0.
        Old,
    }

    fn short(pid: u16, product: &str) -> HidInfo {
        HidInfo { product: product.into(), ..hid(VID, pid, (0xFF00, 1), (7, 7, 0)) }
    }

    /// Answers like the receiver of the reference's test: only feature 0x1000, at 30%.
    /// Returns what the driver found and how often it pinged each slot.
    fn poll(info: HidInfo, modes: &[(u8, Mode)]) -> (Result<Vec<Found>>, [usize; 256]) {
        let modes = modes.to_vec();
        let pings = Rc::new(RefCell::new([0; 256]));
        let count = pings.clone();
        let fake = Fake::new(move |_, r| {
            assert_eq!((r.len(), r[0]), (7, 0x10));
            let error = |code| Some(vec![vec![r[0], r[1], 0x8F, r[2], r[3], code, 0]]);
            let reply = |p: [u8; 3]| Some(vec![vec![r[0], r[1], r[2], r[3], p[0], p[1], p[2]]]);
            if r[2..4] == [0x00, 0x1D] {
                assert_eq!(r[4..], [0, 0, 0x5A]);
                count.borrow_mut()[usize::from(r[1])] += 1;
            }
            let Some((_, mode)) = modes.iter().find(|(slot, _)| *slot == r[1]) else {
                return error(0x08);
            };
            match (r[2], r[3]) {
                (0x00, 0x1D) => {
                    let first = count.borrow()[usize::from(r[1])] == 1;
                    match mode {
                        Mode::Waking if first => Some(vec![]),
                        Mode::Waking | Mode::Awake => reply([2, 0, 0x5A]),
                        Mode::Silent => Some(vec![]),
                        Mode::WriteFails => None,
                        Mode::Unlinked => error(ERROR_NO_LINK),
                        Mode::Old => error(ERROR_INVALID_COMMAND),
                    }
                }
                (0x00, 0x0D) => reply([if r[4..6] == [0x10, 0x00] { 2 } else { 0 }, 0, 0]),
                (0x02, 0x0D) => reply([30, 0, 0]),
                (0x81, 0x0D) if *mode == Mode::Old => reply([42, 0, 0]),
                _ => panic!("unexpected request {r:02x?}"),
            }
        });
        let found = fake.poll(&[info]);
        let pings = *pings.borrow();
        (found, pings)
    }

    fn levels(found: &[Found]) -> Vec<(&str, Outcome, Option<u8>)> {
        found.iter().map(|f| (&*f.slot, f.reading.outcome, f.reading.percent)).collect()
    }

    #[test]
    fn retries_one_waking_device_per_poll() {
        let nano = || short(0xC534, "USB Receiver");
        let (found, pings) = poll(nano(), &[(1, Mode::Waking), (2, Mode::Unlinked)]);
        assert_eq!(
            levels(&found.unwrap()),
            [("1", Outcome::Fresh, Some(30)), ("2", Outcome::Offline, None)]
        );
        assert_eq!(pings[1..=6], [2, 1, 1, 1, 1, 1]);

        let (found, pings) =
            poll(nano(), &[(1, Mode::Silent), (2, Mode::Silent), (3, Mode::Awake)]);
        assert_eq!(
            levels(&found.unwrap()),
            [
                ("1", Outcome::Asleep, None),
                ("2", Outcome::Asleep, None),
                ("3", Outcome::Fresh, Some(30))
            ]
        );
        assert_eq!(pings[1..=3], [2, 1, 1]);

        let (_, pings) = poll(short(0xC548, "USB Receiver"), &[(1, Mode::Silent)]);
        assert_eq!(pings[1], 1);
    }

    #[test]
    fn reads_old_devices_and_survives_a_failed_write() {
        let nano = short(0xC534, "USB Receiver");
        let (found, _) = poll(nano, &[(1, Mode::WriteFails), (3, Mode::Old)]);
        assert_eq!(levels(&found.unwrap()), [("3", Outcome::Fresh, Some(42))]);
    }

    #[test]
    fn an_empty_receiver_is_not_an_error() {
        assert!(poll(short(0xC52B, "USB Receiver"), &[]).0.unwrap().is_empty());
    }

    #[test]
    fn a_sleeping_bluetooth_device_is_not_taken_for_a_receiver() {
        let mouse = || HidInfo { bus: Bus::Bluetooth, ..short(0xB034, "MX Master 3S Mouse") };
        let (found, pings) = poll(mouse(), &[(DIRECT, Mode::Silent)]);
        let found = found.unwrap();
        assert_eq!(levels(&found), [("255", Outcome::Asleep, None)]);
        assert_eq!((found[0].kind, found[0].link), (DeviceKind::Mouse, Link::Bluetooth));
        assert_eq!((pings[1], pings[255]), (0, 1));
        let (found, _) = poll(mouse(), &[(DIRECT, Mode::WriteFails)]);
        assert_eq!(found.unwrap()[0].reading.outcome, Outcome::Offline);
    }

    /// A long-only device with a name, a unit id and the given battery feature.
    fn describe_with(feature: u16, status: [u8; 3]) -> Vec<Found> {
        let info = HidInfo {
            product: "USB Receiver".into(),
            ..hid(VID, 0xC54D, (0xFF00, 2), (20, 20, 0))
        };
        let fake = Fake::new(move |_, r| {
            assert_eq!((r.len(), r[0]), (20, 0x11));
            let reply = |params: &[u8]| {
                let mut reply = vec![0u8; 20];
                reply[..4].copy_from_slice(&r[..4]);
                reply[4..4 + params.len()].copy_from_slice(params);
                // Traffic of another program comes first and must be skipped.
                Some(vec![vec![0x11, r[1], r[2], r[3] ^ 0x01, 99, 99, 99], reply])
            };
            if r[1] != 1 {
                return Some(vec![vec![0x10, r[1], 0x8F, r[2], r[3], 0x08, 0]]);
            }
            let name = b"PRO X SUPERLIGHT 2";
            match (r[2], r[3] >> 4) {
                (0, 1) => reply(&[4, 5, 0x5A]),
                (0, 0) => match u16::from_be_bytes([r[4], r[5]]) {
                    0x0005 => reply(&[3]),
                    0x0003 => reply(&[7]),
                    f if f == feature => reply(&[9]),
                    _ => reply(&[0]),
                },
                (3, 0) => reply(&[name.len() as u8]),
                (3, 1) => {
                    let rest = &name[usize::from(r[4])..];
                    reply(&rest[..rest.len().min(16)])
                }
                (3, 2) => reply(&[3]),
                (7, 0) => reply(&[1, 0xDE, 0xAD, 0xBE, 0xEF]),
                (9, _) => reply(&status),
                _ => panic!("unexpected request {r:02x?}"),
            }
        });
        fake.poll(&[info]).unwrap()
    }

    #[test]
    fn describes_the_device_behind_a_receiver() {
        let found = describe_with(0x1004, [87, 4, 1]);
        let [f] = &found[..] else { panic!("{found:?}") };
        assert_eq!(f.name.as_deref(), Some("Logitech PRO X SUPERLIGHT 2"));
        assert_eq!(f.unit.as_deref(), Some("logitech:deadbeef"));
        assert_eq!((f.kind, f.link, f.coarse), (DeviceKind::Mouse, Link::Receiver, false));
        assert_eq!(f.reading, BatteryReading::fresh(Some(87), Some(true)));

        let voltage = &describe_with(0x1001, [0x0F, 0x95, 0x80])[0];
        assert_eq!(voltage.reading, BatteryReading::fresh(Some(80), Some(true)));
        assert!(voltage.coarse);
        assert!(describe_with(0x4242, [0; 3]).is_empty(), "no battery feature");
    }

    #[test]
    fn never_invents_a_level() {
        assert_eq!(unified(0, 0, 0).0, None);
        assert_eq!(unified(0, 2, 0), (Some(20), false, true));
        assert_eq!(level_status(0, 1), (None, true, false));
        assert_eq!(level_status(0, 3), (Some(100), false, false));
        assert_eq!(level_status(101, 0).0, None);
    }

    #[test]
    fn stays_away_from_bootloaders_and_other_protocols() {
        let matches = |info: HidInfo| Logitech.matches(&info, std::slice::from_ref(&info));
        assert!(matches(short(0xC52B, "USB Receiver")));
        assert!(!matches(short(0xAAAC, "USB BootLoader")));
        assert!(!matches(short(0xC52B, "USB Receiver DFU")));
        assert!(!matches(short(0x0AF7, "PRO X 2")));
        assert!(!matches(hid(VID, 0xC52B, (0xFF00, 1), (7, 32, 0))));
        assert!(!matches(hid(VID, 0xC547, (0xFF43, 0x0302), (20, 20, 0))));
    }

    #[test]
    fn one_unit_is_polled_once() {
        let at = |usage, col, unit| HidInfo {
            path: format!(r"\\?\hid#vid_046d&pid_c547&mi_02&col0{col}#8&{unit}&0&000{col}#{{4d}}"),
            ..hid(VID, 0xC547, (0xFF00, usage), (0, 0, 0))
        };
        let present = [at(1, 1, "a"), at(2, 2, "a"), at(1, 1, "b"), at(2, 2, "b")];
        let polled = present.each_ref().map(|i| Logitech.matches(i, &present));
        assert_eq!(polled, [false, true, false, true]);
    }
}
