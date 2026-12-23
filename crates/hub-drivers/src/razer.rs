//! Razer mice, keyboards and their receivers.
//! Ported from Wireless-Device-Battery-Monitor (GPL-3.0), see `docs/protocols/razer.md`.
//!
//! A 90-byte feature report: `[status][transaction][2: remaining][protocol][size][class][command]
//! [80: arguments][xor of bytes 2 to 87][reserved]`.

use std::thread::sleep;

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome};
use hub_transport::{HidDevice, HidTransport};

use crate::query::{is_first, ms, no_answer, same_product};
use crate::{Driver, Found};

const VID: u16 = 0x1532;
/// The report and its id, which is 0.
const REPORT_LEN: usize = 91;
const MOUSE: u8 = 0x1F;
const OLD_MOUSE: u8 = 0x3F;
const WIRELESS_KEYBOARD: u8 = 0x9F;

pub struct Razer;

impl Driver for Razer {
    fn matches(&self, info: &HidInfo, present: &[HidInfo]) -> bool {
        accepts(info) && is_first(info, present, accepts)
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let mut failure = no_answer();
        for candidate in same_product(info, present).filter(|i| accepts(i)) {
            match transport.open(candidate).and_then(|d| read(&*d, candidate, present)) {
                Ok(found) => return Ok(found),
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }
}

fn accepts(info: &HidInfo) -> bool {
    info.vid == VID && info.sizes.feature == 91 && kind(info.pid).is_some()
}

fn kind(pid: u16) -> Option<DeviceKind> {
    if KEYBOARDS.contains(&pid) {
        Some(DeviceKind::Keyboard)
    } else if MICE.contains(&pid) {
        Some(DeviceKind::Mouse)
    } else {
        None
    }
}

/// The transaction id that a keyboard's battery answers to, where it is documented.
fn keyboard_transaction(pid: u16) -> Option<u8> {
    match pid {
        0x025C | 0x0271 | 0x0290 | 0x0296 | 0x02BA | 0x02C9 | 0x02D2 | 0x02D5 => {
            Some(WIRELESS_KEYBOARD)
        }
        0x0258 | 0x0292 | 0x0298 | 0x02B9 | 0x02CD | 0x02D4 | 0x02D7 => Some(0x1F), // on the cable
        0x025A => Some(0x3F),                                                       // on the cable
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Arguments(Vec<u8>),
    /// The receiver could not reach the device.
    Timeout,
    Unsupported,
    Silence,
}

struct Query {
    transaction: u8,
    class: u8,
    command: u8,
    size: u8,
    argument: u8,
}

impl Query {
    fn power(transaction: u8, command: u8) -> Self {
        Self { transaction, class: 0x07, command, size: 0x02, argument: 0 }
    }

    fn report(&self) -> [u8; REPORT_LEN] {
        let mut report = [0; REPORT_LEN];
        report[2] = self.transaction;
        report[6..10].copy_from_slice(&[self.size, self.class, self.command, self.argument]);
        report[89] = checksum(&report);
        report
    }

    /// `None` when the reply belongs to another request, such as one from Synapse.
    fn parse<'a>(&self, reply: &'a [u8; REPORT_LEN]) -> Option<(u8, &'a [u8])> {
        let head = [self.transaction, 0, 0, 0, self.size, self.class, self.command];
        let valid = reply[2..9] == head && reply[89] == checksum(reply);
        valid.then_some((reply[1], &reply[9..89]))
    }

    fn send(&self, device: &dyn HidDevice, attempts: usize, waits: [u64; 2]) -> Result<Answer> {
        let mut answer = Answer::Silence;
        let mut busy = false;
        for attempt in 0..attempts {
            if !busy {
                device.send_feature(&self.report())?;
            }
            sleep(ms(waits[attempt.min(1)]));
            busy = false;
            answer = Answer::Silence;
            let mut reply = [0; REPORT_LEN];
            // The device refuses to answer at times; the next attempt asks again.
            if device.get_feature(&mut reply).is_err() {
                continue;
            }
            match self.parse(&reply) {
                Some((0x01, _)) => busy = true,
                Some((0x02, arguments)) => return Ok(Answer::Arguments(arguments.to_vec())),
                Some((0x04, _)) => answer = Answer::Timeout,
                Some((0x03 | 0x05, _)) => return Ok(Answer::Unsupported),
                _ => {}
            }
        }
        Ok(answer)
    }
}

fn checksum(report: &[u8; REPORT_LEN]) -> u8 {
    report[3..89].iter().fold(0, |sum, b| sum ^ b)
}

/// The level, or why there is none. `None` when the device has no battery at this id.
fn battery(device: &dyn HidDevice, transaction: u8, waits: [u64; 2]) -> Result<Answer> {
    Query::power(transaction, 0x80).send(device, 8, waits)
}

fn reading(
    device: &dyn HidDevice,
    transaction: u8,
    waits: [u64; 2],
    arguments: &[u8],
) -> Result<BatteryReading> {
    let state = Query::power(transaction, 0x84).send(device, 8, waits)?;
    let charging = match state {
        Answer::Arguments(a) => Some(a[1] == 1),
        _ => None,
    };
    let level = (u32::from(arguments[1]) * 100 + 127) / 255;
    // A device that answers is not at 0% unless it is being charged.
    let percent = Some(level as u8).filter(|l| *l > 0 || charging == Some(true));
    Ok(BatteryReading::fresh(percent, charging))
}

fn read(device: &dyn HidDevice, info: &HidInfo, present: &[HidInfo]) -> Result<Vec<Found>> {
    let kind = kind(info.pid).unwrap_or(DeviceKind::Other);
    if let Some(slots) = shared_receiver(device)? {
        let mut list = Vec::new();
        for (transaction, active, pid) in slots {
            let kind = if transaction == MOUSE { DeviceKind::Mouse } else { DeviceKind::Keyboard };
            let waits = [15, 40];
            let reading = match active {
                false => BatteryReading::missing(Outcome::Offline),
                true => match battery(device, transaction, waits)? {
                    Answer::Arguments(a) => reading(device, transaction, waits, &a)?,
                    Answer::Timeout => BatteryReading::missing(Outcome::Asleep),
                    _ => BatteryReading::missing(Outcome::NoResponse),
                },
            };
            list.push(found(&shared_name(pid, kind, present), kind, Link::Receiver, reading));
        }
        return Ok(list);
    }

    let keyboard = keyboard_transaction(info.pid);
    let waits = if keyboard.is_some() { [5, 5] } else { [15, 40] };
    let known = keyboard.map(|t| [t]);
    let candidates: &[u8] =
        known.as_ref().map_or(&[MOUSE, OLD_MOUSE, 0xFF, 0x08, WIRELESS_KEYBOARD], |t| &t[..]);
    let link = if wired(info) { Link::Usb } else { Link::Receiver };
    let name = clean_name(&info.product);
    let (mut unreachable, mut refused) = (false, false);
    let mut list = Vec::new();
    for &transaction in candidates {
        match battery(device, transaction, waits)? {
            Answer::Arguments(a) => {
                let reading = reading(device, transaction, waits, &a)?;
                list.push(found(name, kind, link, reading));
                break;
            }
            // Can also mean a wrong transaction id, so the others are still tried.
            Answer::Timeout => unreachable = true,
            Answer::Unsupported => refused = true,
            Answer::Silence => {}
        }
    }
    if list.is_empty() {
        if unreachable {
            // The receiver cannot tell a sleeping device from one that is off.
            list.push(found(name, kind, link, BatteryReading::missing(Outcome::Asleep)));
        } else if refused {
            return Ok(list); // no battery
        } else {
            return Err(no_answer());
        }
    }

    // A mouse can be paired to the keyboard's receiver. One with its own receiver is read there.
    let own_mouse = present.iter().any(|i| i.vid == VID && MICE.contains(&i.pid));
    if keyboard == Some(WIRELESS_KEYBOARD) && !own_mouse {
        for transaction in [MOUSE, OLD_MOUSE] {
            match battery(device, transaction, waits)? {
                Answer::Arguments(a) => {
                    let reading = reading(device, transaction, waits, &a)?;
                    let mouse =
                        Found::new("Razer mouse", DeviceKind::Mouse, Link::Receiver, reading);
                    list.push(Found { slot: "mouse".into(), ..mouse });
                    break;
                }
                Answer::Unsupported => {}
                Answer::Timeout | Answer::Silence => break,
            }
        }
    }
    Ok(list)
}

/// The name joins the cable and the receiver, which have different product ids.
fn found(name: &str, kind: DeviceKind, link: Link, reading: BatteryReading) -> Found {
    let slot = if kind == DeviceKind::Mouse { "mouse" } else { "keyboard" };
    Found {
        slot: slot.into(),
        unit: Some(format!("razer:{}", name.to_lowercase().replace(' ', "-"))),
        ..Found::new(name, kind, link, reading)
    }
}

type Slot = (u8, bool, u16);

/// HyperSpeed Multi-Device receivers list their mouse and their keyboard:
/// `[2][active, product id][active, product id]`.
fn shared_receiver(device: &dyn HidDevice) -> Result<Option<[Slot; 2]>> {
    let query =
        Query { transaction: MOUSE, class: 0x00, command: 0xBF, size: 0x31, argument: 0x10 };
    // Local to the receiver, so it answers fast; waiting longer lets Synapse replace the reply.
    let Answer::Arguments(a) = query.send(device, 4, [5, 5])? else { return Ok(None) };
    let [2, first @ (0 | 1), a, b, second @ (0 | 1), c, d, ..] = a[..] else { return Ok(None) };
    let (mouse, keyboard) = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
    let vacant = |pid| pid == 0 || pid == 0xFFFF;
    if vacant(mouse) || vacant(keyboard) || mouse == keyboard {
        return Ok(None);
    }
    Ok(Some([(MOUSE, first == 1, mouse), (WIRELESS_KEYBOARD, second == 1, keyboard)]))
}

/// A device on a shared receiver has no description of its own.
fn shared_name(pid: u16, kind: DeviceKind, present: &[HidInfo]) -> String {
    if let Some(own) =
        present.iter().find(|i| (i.vid, i.pid) == (VID, pid) && !i.product.is_empty())
    {
        return clean_name(&own.product).into();
    }
    match pid {
        0x00A8 => "Razer Naga V2 Pro".into(),
        0x00DF => "Razer Viper V3 Pro SE".into(),
        0x0296 => "Razer DeathStalker V2 Pro Tenkeyless".into(),
        0x02D5 => "Razer BlackWidow V4 Tenkeyless HyperSpeed".into(),
        _ if kind == DeviceKind::Mouse => format!("Razer mouse {pid:04X}"),
        _ => format!("Razer keyboard {pid:04X}"),
    }
}

fn wired(info: &HidInfo) -> bool {
    info.pid == 0x00A5
        || info.product.contains("Wired")
        || keyboard_transaction(info.pid).is_some_and(|t| t != WIRELESS_KEYBOARD)
}

fn clean_name(product: &str) -> &str {
    let mut name = product.trim();
    for suffix in [
        " HyperSpeed Dongle",
        " Dongle",
        " (Wired)",
        " (Wireless)",
        " Wireless Receiver",
        " Receiver",
    ] {
        name = name.strip_suffix(suffix).unwrap_or(name);
    }
    if name.is_empty() { "Razer device" } else { name }
}

// From OpenRazer at cd5c4243bfafb08df7e2d2963367c3c150626eac, through the reference.
#[rustfmt::skip]
const KEYBOARDS: [u16; 126] = [
    0x010D, 0x010E, 0x010F, 0x0111, 0x0113, 0x0118, 0x011A, 0x011B, 0x011C, 0x0201, 0x0202, 0x0203,
    0x0204, 0x0205, 0x0207, 0x0208, 0x0209, 0x020F, 0x0210, 0x0211, 0x0214, 0x0216, 0x0217, 0x021A,
    0x021E, 0x021F, 0x0220, 0x0221, 0x0224, 0x0225, 0x0226, 0x0227, 0x0228, 0x022A, 0x022B, 0x022C,
    0x022D, 0x022F, 0x0232, 0x0233, 0x0234, 0x0235, 0x0237, 0x0239, 0x023A, 0x023B, 0x023F, 0x0240,
    0x0241, 0x0243, 0x0244, 0x0245, 0x0246, 0x024A, 0x024B, 0x024C, 0x024D, 0x024E, 0x0252, 0x0253,
    0x0255, 0x0256, 0x0257, 0x0258, 0x0259, 0x025A, 0x025C, 0x025D, 0x025E, 0x0266, 0x0268, 0x0269,
    0x026A, 0x026B, 0x026C, 0x026D, 0x026E, 0x026F, 0x0270, 0x0271, 0x0276, 0x0279, 0x027A, 0x0282,
    0x0287, 0x028A, 0x028B, 0x028C, 0x028D, 0x028F, 0x0290, 0x0292, 0x0293, 0x0294, 0x0295, 0x0296,
    0x0298, 0x029D, 0x029E, 0x029F, 0x02A0, 0x02A1, 0x02A2, 0x02A3, 0x02A5, 0x02A6, 0x02A7, 0x02B0,
    0x02B6, 0x02B8, 0x02B9, 0x02BA, 0x02C5, 0x02C6, 0x02C7, 0x02C9, 0x02CD, 0x02CF, 0x02D2, 0x02D4,
    0x02D5, 0x02D7, 0x02E0, 0x02E1, 0x02EA, 0x0A24,
];

#[rustfmt::skip]
const MICE: [u16; 121] = [
    0x0013, 0x0015, 0x0016, 0x001F, 0x0020, 0x0024, 0x0025, 0x0029, 0x002E, 0x002F, 0x0032, 0x0034,
    0x0036, 0x0037, 0x0038, 0x0039, 0x003E, 0x003F, 0x0040, 0x0041, 0x0042, 0x0043, 0x0044, 0x0045,
    0x0046, 0x0048, 0x004C, 0x004F, 0x0050, 0x0053, 0x0054, 0x0059, 0x005A, 0x005B, 0x005C, 0x005E,
    0x005F, 0x0060, 0x0062, 0x0064, 0x0065, 0x0067, 0x006A, 0x006B, 0x006C, 0x006E, 0x006F, 0x0070,
    0x0071, 0x0072, 0x0073, 0x0077, 0x0078, 0x007A, 0x007B, 0x007C, 0x007D, 0x0080, 0x0083, 0x0084,
    0x0085, 0x0086, 0x0088, 0x008A, 0x008C, 0x008D, 0x008F, 0x0090, 0x0091, 0x0094, 0x0095, 0x0096,
    0x0098, 0x0099, 0x009A, 0x009C, 0x009E, 0x009F, 0x00A1, 0x00A3, 0x00A5, 0x00A6, 0x00A7, 0x00A8,
    0x00AA, 0x00AB, 0x00AF, 0x00B0, 0x00B2, 0x00B3, 0x00B4, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BE,
    0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C7, 0x00C8, 0x00CB, 0x00CC, 0x00CD,
    0x00D0, 0x00D1, 0x00D3, 0x00D4, 0x00D6, 0x00D7, 0x00DA, 0x00DB, 0x00DE, 0x00DF, 0x00E0, 0x00E5,
    0x00E6,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Fake, hid};

    fn device(pid: u16, product: &str) -> HidInfo {
        HidInfo { product: product.into(), ..hid(VID, pid, (0x01, 0x02), (8, 0, 91)) }
    }

    /// Fills in a valid reply to `request`.
    fn reply(request: &[u8], status: u8, arguments: &[u8]) -> Vec<u8> {
        let mut reply: [u8; REPORT_LEN] = request.try_into().unwrap();
        reply[1] = status;
        reply[9..89].fill(0);
        reply[9..9 + arguments.len()].copy_from_slice(arguments);
        reply[89] = checksum(&reply);
        reply.to_vec()
    }

    /// A device that knows one transaction id and has no slot list.
    fn single(transaction: u8, status: u8, level: u8, charging: u8) -> Fake {
        Fake::new(move |_, r| {
            Some(vec![match (r[2], r[7], r[8]) {
                (t, 0x07, 0x80) if t == transaction => reply(r, status, &[0, level]),
                (t, 0x07, 0x84) if t == transaction => reply(r, 0x02, &[0, charging]),
                _ => reply(r, 0x05, &[]),
            }])
        })
    }

    #[test]
    fn builds_the_documented_request() {
        let report = Query::power(0x1F, 0x80).report();
        assert_eq!(report[..10], [0, 0, 0x1F, 0, 0, 0, 0x02, 0x07, 0x80, 0]);
        assert_eq!(report[89], 0x02 ^ 0x07 ^ 0x80);
    }

    #[test]
    fn finds_the_transaction_id_and_joins_cable_and_receiver() {
        let fake = single(0xFF, 0x02, 191, 1);
        let cable = &fake.poll(&[device(0x007A, "Razer Viper Ultimate (Wired)")]).unwrap()[0];
        let dongle = &fake.poll(&[device(0x007B, "Razer Viper Ultimate Dongle")]).unwrap()[0];
        assert_eq!(cable.reading, BatteryReading::fresh(Some(75), Some(true)));
        assert_eq!((cable.link, dongle.link), (Link::Usb, Link::Receiver));
        assert_eq!(cable.name.as_deref(), Some("Razer Viper Ultimate"));
        assert_eq!(cable.unit, dongle.unit);
    }

    #[test]
    fn tells_asleep_from_no_battery_and_from_silence() {
        let mouse = [device(0x007B, "Razer Viper Ultimate Dongle")];
        let asleep = single(0x1F, 0x04, 0, 0).poll(&mouse).unwrap();
        assert_eq!(asleep[0].reading.outcome, Outcome::Asleep);
        assert!(single(0x00, 0, 0, 0).poll(&mouse).unwrap().is_empty());
        assert!(Fake::new(|_, _| Some(vec![])).poll(&mouse).is_err());
        let empty = single(0x1F, 0x02, 0, 0).poll(&mouse).unwrap();
        assert_eq!(empty[0].reading.percent, None);
    }

    #[test]
    fn ignores_replies_meant_for_synapse_and_damaged_ones() {
        let query = Query::power(0x1F, 0x80);
        let good: [u8; REPORT_LEN] = reply(&query.report(), 0x02, &[0, 200]).try_into().unwrap();
        assert!(query.parse(&good).is_some());
        for at in [2, 7, 8, 10, 89] {
            let mut bad = good;
            bad[at] ^= 1;
            assert!(query.parse(&bad).is_none(), "byte {at}");
        }
    }

    #[test]
    fn reads_both_devices_of_a_shared_receiver() {
        let fake = Fake::new(|_, r| {
            Some(vec![match (r[2], r[7], r[8]) {
                (0x1F, 0x00, 0xBF) => {
                    assert_eq!((r[6], r[9]), (0x31, 0x10));
                    reply(r, 0x02, &[2, 1, 0x00, 0xA8, 0, 0x02, 0x96])
                }
                (0x1F, 0x07, 0x80) => reply(r, 0x02, &[0, 255]),
                (0x1F, 0x07, 0x84) => reply(r, 0x02, &[0, 0]),
                _ => panic!("the keyboard is off and must not be asked"),
            }])
        });
        let found = fake.poll(&[device(0x00A8, "")]).unwrap();
        let seen: Vec<_> = found
            .iter()
            .map(|f| (f.name.as_deref().unwrap(), f.reading.outcome, f.reading.percent))
            .collect();
        assert_eq!(
            seen,
            [
                ("Razer Naga V2 Pro", Outcome::Fresh, Some(100)),
                ("Razer DeathStalker V2 Pro Tenkeyless", Outcome::Offline, None),
            ]
        );
    }

    #[test]
    fn only_listed_products_are_asked() {
        let matches = |info: HidInfo| Razer.matches(&info, std::slice::from_ref(&info));
        assert!(matches(device(0x007B, "")));
        assert!(!matches(device(0xF007, "")));
        assert!(!matches(hid(VID, 0x007B, (1, 2), (8, 0, 0))));
    }
}
