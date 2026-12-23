//! The Rongyuan family: keyboards of many brands (Attack Shark, Akko, Epomaker, Ajazz and
//! others) and their 2.4 GHz receivers, which also take mice.
//! Ported from Wireless-Device-Battery-Monitor and sharkfin (both GPL-3.0), see
//! `docs/protocols/rongyuan.md`.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link, Outcome, ReportSizes};
use hub_transport::{HidDevice, HidTransport};

use crate::boards::{Board, board, is_cable};
use crate::query::{is_first, no_answer};
use crate::{Driver, Found};

const REPORT_LEN: usize = 65;

/// Vendor id << 16 | product id.
#[rustfmt::skip]
static RECEIVERS: &[u32] = &[
    0x046A_012F, 0x0DB0_197E, 0x0DB0_8E9A, 0x145F_0376, 0x145F_038D, 0x14A5_C045, 0x25AA_2008, 0x25AA_4008,
    0x25AA_4018, 0x3151_4011, 0x3151_4014, 0x3151_4017, 0x3151_4021, 0x3151_4027, 0x3151_402D, 0x3151_4038,
    0x3151_5006, 0x3151_5007, 0x3151_5008, 0x3151_5020, 0x3151_5026, 0x3151_502B, 0x3151_5031, 0x3151_5037,
    0x3151_5038, 0x3151_503D, 0x3151_503F, 0x3151_5040, 0x3151_5042, 0x3151_5045, 0x3151_504B, 0x3151_504E,
    0x3151_5050, 0x3151_5052, 0x3151_5055, 0x3151_505A, 0x342D_E3E0, 0x342D_E3E1, 0x342D_E3E2, 0x342D_E3E6,
    0x342D_E3E7, 0x342D_E3E8, 0x342D_E3F5, 0x342D_E3F6, 0x342D_E3F7, 0x342D_E3FB, 0x342D_E3FC, 0x342D_E3FD,
    0x347A_A302, 0x347A_A305, 0x374A_A205, 0x374A_A217, 0x374A_A220, 0x374A_A223, 0x374A_A226, 0x374A_A229,
    0x374A_A234, 0x374A_A237, 0x374A_A251, 0x374A_A263, 0x374A_A268, 0x374A_A272, 0x374A_A281, 0x374A_A311,
    0x374A_A314, 0x374A_A319, 0x374A_A322, 0x374A_A329, 0x374A_A334, 0x374A_A340, 0x374A_A355, 0x379A_1804,
    0x379A_1806, 0x379A_1807, 0x38A9_0002, 0x38EE_0000, 0x38EE_0002, 0x38EE_0004, 0x38EE_0039, 0x391D_1A04,
    0x391D_1A08, 0x391D_1A0E, 0x391D_1A13, 0x391D_1A25, 0x391D_1A2B, 0x391D_1A34, 0x391D_2017, 0x391D_2A05,
];

pub const K86_MODEL: u32 = 1168;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub keyboard: BatteryReading,
    pub mouse: BatteryReading,
}

/// The receiver holds one answer at a time, so its users take turns.
static TURN: Mutex<()> = Mutex::new(());

pub fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is connected through a collection.
#[derive(Default)]
struct Seen {
    model: Option<u32>,
    /// How often it was asked since it connected.
    tries: u8,
    /// It was gone in the meantime, so it can be another one now.
    stale: bool,
}

/// By the path of the collection, and the slot.
static SEEN: Mutex<BTreeMap<(String, Slot), Seen>> = Mutex::new(BTreeMap::new());
const MODEL_TRIES: u8 = 3;

fn seen() -> MutexGuard<'static, BTreeMap<(String, Slot), Seen>> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The keyboard that was last connected through this collection.
pub fn keyboard_at(path: &str) -> Option<Board> {
    seen().get(&(path.into(), Slot::Keyboard)).and_then(|s| s.model).and_then(board)
}

/// Asks once for each time that the device connects.
fn model(
    device: &dyn HidDevice,
    path: &str,
    slot: Slot,
    online: bool,
    may_ask: bool,
) -> Option<u32> {
    let mut all = seen();
    let seen = all.entry((path.into(), slot)).or_default();
    if !online {
        (seen.stale, seen.tries) = (true, 0);
        return None;
    }
    if may_ask && (seen.stale || seen.model.is_none()) && seen.tries < MODEL_TRIES {
        seen.tries += 1;
        if let Ok(model) = identify(device, slot) {
            (seen.model, seen.stale) = (Some(model), false);
        }
    }
    seen.model.filter(|_| !seen.stale)
}

/// Joins the cable and the receiver of a keyboard. Two of the same model count as one.
fn unit(board: Board) -> String {
    match board.model {
        // From when it was the only one. What the user chose for it is saved with this id.
        K86_MODEL => "3151:4015".into(),
        model => format!("rongyuan:{model}"),
    }
}

/// Some ids belong to a receiver of one brand and to a cable of another. They count as receivers.
pub fn is_receiver(info: &HidInfo) -> bool {
    RECEIVERS.contains(&(u32::from(info.vid) << 16 | u32::from(info.pid)))
        && info.interface == 2
        && (info.usage_page, info.usage) == (0xFFFF, 0x0002)
}

pub fn is_keyboard(info: &HidInfo) -> bool {
    // Usage 1 is also that of a collection that takes no commands. Without sizes, 2 is the safe one.
    let no_sizes = info.sizes == ReportSizes::default();
    info.usage_page == 0xFFFF
        && (info.usage == 2 && no_sizes || matches!(info.usage, 1 | 2) && info.sizes.feature == 65)
        && is_cable(info.vid, info.pid)
        && !RECEIVERS.contains(&(u32::from(info.vid) << 16 | u32::from(info.pid)))
}

pub struct Receiver;

impl Driver for Receiver {
    fn matches(&self, info: &HidInfo, _: &[HidInfo]) -> bool {
        is_receiver(info)
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let _turn = turn();
        let device = transport.open(info)?;
        let status = read(&*device)?.ok_or_else(no_answer)?;
        let mut list = Vec::new();
        let online = |reading: BatteryReading| reading.outcome == Outcome::Fresh;

        let model_of = |slot, online, may_ask| model(&*device, &info.path, slot, online, may_ask);
        let keyboard = model_of(Slot::Keyboard, online(status.keyboard), true).and_then(board);
        // A keyboard on its cable leaves its receiver empty.
        let mut wired = present.iter().filter(|i| is_keyboard(i));
        let guess = wired.find_map(|i| keyboard_at(&i.path)).filter(|_| !online(status.keyboard));
        list.push(Found {
            slot: "keyboard".into(),
            unit: keyboard.map(unit),
            name: match keyboard {
                Some(board) => Some(board.name.into()),
                None if !online(status.keyboard) => None,
                None => Some(described(info, "keyboard")),
            },
            // Without a name, only a keyboard that is known from before is listed.
            kind: match guess {
                None if !online(status.keyboard) => DeviceKind::Other,
                _ => DeviceKind::Keyboard,
            },
            link: Link::Receiver,
            reading: status.keyboard,
            guess: guess.map(unit),
            coarse: false,
        });
        // While there is a keyboard, a program of its maker may be talking to it.
        let may_ask = info.vid == 0x3151 && !online(status.keyboard);
        let mouse = model_of(Slot::Mouse, online(status.mouse), may_ask);
        list.push(Found {
            slot: "mouse".into(),
            unit: None,
            name: online(status.mouse).then(|| match mouse.and_then(mouse_name) {
                Some(name) => name.into(),
                None => described(info, "mouse"),
            }),
            kind: if online(status.mouse) { DeviceKind::Mouse } else { DeviceKind::Other },
            link: Link::Receiver,
            reading: status.mouse,
            guess: None,
            coarse: false,
        });
        Ok(list)
    }
}

/// From the name of the receiver, which can have the brand: "AJAZZ 2.4G 8K".
fn described(info: &HidInfo, noun: &str) -> String {
    const LINK: [&str; 11] = [
        "2.4G", "2.4GHZ", "8K", "4K", "2K", "1K", "RECEIVER", "WIRELESS", "DONGLE", "USB", "GAMING",
    ];
    let words = info.product.split_whitespace().filter(|word| {
        let word = word.to_uppercase();
        !LINK.contains(&&*word) && !matches!(&*word, "KEYBOARD" | "MOUSE")
    });
    let brand = words.collect::<Vec<_>>().join(" ");
    match (info.vid, info.pid, noun) {
        (0x3151, 0x402D, "mouse")
            if brand.is_empty() || brand.eq_ignore_ascii_case("attack shark") =>
        {
            "Attack Shark R3".into()
        }
        _ if brand.is_empty() => format!("2.4G wireless {noun}"),
        _ => format!("{brand} wireless {noun}"),
    }
}

fn mouse_name(model: u32) -> Option<&'static str> {
    Some(match model {
        1754 | 3767 => "Ajazz AJ159 Pro",
        1755 | 3346 | 3806 => "Ajazz AJ159 APEX",
        3407 => "Ajazz AJ159P MC Pro",
        1851 | 3766 => "Ajazz AJ179 Pro",
        1852 | 3849 => "Ajazz AJ179 APEX",
        3441 => "Ajazz AJ179P MC Pro",
        _ => return None,
    })
}

/// The keyboards on their cable. It has no query for the battery, but it tells the model.
pub struct Cable;

impl Driver for Cable {
    fn matches(&self, info: &HidInfo, present: &[HidInfo]) -> bool {
        is_keyboard(info) && is_first(info, present, is_keyboard)
    }

    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        _: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let _turn = turn();
        let device = transport.open(info)?;
        let board = identify_on_cable(&*device, info)?;
        let model = board.map(|b| b.model);
        seen().insert((info.path.clone(), Slot::Keyboard), Seen { model, ..Default::default() });
        // A new model is listed by its own description.
        Ok(board
            .map(|b| Found {
                slot: "keyboard".into(),
                unit: Some(unit(b)),
                ..Found::new(
                    b.name,
                    DeviceKind::Keyboard,
                    Link::Usb,
                    BatteryReading::missing(Outcome::Wired),
                )
            })
            .into_iter()
            .collect())
    }
}

/// `None` for a model that is not in the table.
pub fn identify_on_cable(device: &dyn HidDevice, info: &HidInfo) -> Result<Option<Board>> {
    for _ in 0..MODEL_TRIES {
        let reply = ask(device, &query(IDENTIFY))?;
        if reply[1] == IDENTIFY {
            return Ok(board(model_number(&reply)));
        }
        sleep(Duration::from_millis(50));
    }
    // Known before we asked for numbers: this name on this product is a K86.
    if (info.vid, info.pid, info.product.trim()) == (0x3151, 0x4015, "Gaming Keyboard") {
        return Ok(board(K86_MODEL));
    }
    Err(no_answer())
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

fn ask(device: &dyn HidDevice, command: &[u8]) -> Result<[u8; REPORT_LEN]> {
    send(device, command)?;
    sleep(Duration::from_millis(20));
    let mut reply = [0; REPORT_LEN];
    device.get_feature(&mut reply)?;
    Ok(reply)
}

fn send(device: &dyn HidDevice, command: &[u8]) -> Result<()> {
    let mut report = [0; REPORT_LEN];
    report[1..=command.len()].copy_from_slice(command);
    device.send_feature(&report)
}

const REPLY_WAITS: usize = 1;
const CAN_RELAY: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Keyboard,
    Mouse,
}

impl Slot {
    /// Selects who gets the next command.
    fn route(self) -> u8 {
        match self {
            Self::Keyboard => 0x0A,
            Self::Mouse => 0x05,
        }
    }

    fn offline_flag(self) -> usize {
        match self {
            Self::Keyboard => 4,
            Self::Mouse => 5,
        }
    }
}

fn wait_for(device: &dyn HidDevice, slot: Slot, flag: usize) -> Result<()> {
    for _ in 0..10 {
        let status = ask(device, &[0xF7])?;
        ensure!(status[slot.offline_flag()] == 0, "the device is not connected to its receiver");
        if status[flag] == 1 {
            return Ok(());
        }
        sleep(Duration::from_millis(80));
    }
    bail!("the receiver did not pass the message on")
}

/// Passes a command on to the device. Needs the `turn`, as everything below.
pub fn relay(device: &dyn HidDevice, slot: Slot, command: &[u8]) -> Result<()> {
    wait_for(device, slot, CAN_RELAY)?;
    send(device, &[0xF6, slot.route()])?;
    sleep(Duration::from_millis(20));
    send(device, command)?;
    sleep(Duration::from_millis(80));
    Ok(())
}

/// Asks the device something that needs no arguments. The answer starts with a 0.
pub fn relay_query(device: &dyn HidDevice, slot: Slot, opcode: u8) -> Result<[u8; REPORT_LEN]> {
    relay(device, slot, &query(opcode))?;
    wait_for(device, slot, REPLY_WAITS)?;
    let reply = ask(device, &[0xFC])?;
    ensure!(reply[1] == opcode, "the device gave another answer");
    Ok(reply)
}

const IDENTIFY: u8 = 0x8F;

/// A command without arguments, with its checksum.
fn query(opcode: u8) -> [u8; 8] {
    [opcode, 0, 0, 0, 0, 0, 0, !opcode]
}

fn model_number(reply: &[u8; REPORT_LEN]) -> u32 {
    u32::from_le_bytes([reply[2], reply[3], reply[4], reply[5]])
}

/// Model number of the device in a slot of the receiver.
pub fn identify(device: &dyn HidDevice, slot: Slot) -> Result<u32> {
    let model = model_number(&relay_query(device, slot, IDENTIFY)?);
    ensure!(model != 0 && model != u32::MAX, "the device gave no model number");
    Ok(model)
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
