//! Fans and temperature of a motherboard with a Nuvoton NCT67xx Super I/O chip.
//!
//! Registers and order of the steps from `LpcIO.cs` and `Nct677X.cs` of LibreHardwareMonitor
//! (MPL-2.0), see `docs/protocols/fans.md`.

use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Result, bail, ensure};

use crate::control::{Bank, FanInfo, Journal, SensorInfo, Speed};

/// The configuration of the chip is one for the whole computer. Whatever else in this process
/// uses it holds this meanwhile.
pub static CONFIGURATION: Mutex<()> = Mutex::new(());

const WAIT: Duration = Duration::from_millis(100);
/// Giving a fan back matters more than good manners: after this it is done anyway.
const LONG_WAIT: Duration = Duration::from_secs(1);
const MINIMUM: u8 = 30;

/// The ports of the chip, and the lock that monitoring programs share.
pub trait Ports {
    /// False when another program does not give it up in time.
    fn reserve(&mut self, wait: Duration) -> bool;
    fn free(&mut self);
    /// Configuration ports: 0 for 2E and 2F, 1 for 4E and 4F.
    fn select(&mut self, slot: u8) -> Result<()>;
    /// Opens the ports that the chip names in its configuration, and no others.
    fn open_ranges(&mut self) -> Result<()>;
    fn read(&mut self, port: u16) -> Result<u8>;
    fn write(&mut self, port: u16, value: u8) -> Result<()>;
}

struct Model {
    /// Identification and revision. The last digit of some revisions varies.
    id: u16,
    mask: u16,
    name: &'static str,
    fans: usize,
    /// Where the current speeds are read.
    outputs: &'static [u16; 7],
}

const OLD_OUTPUTS: &[u16; 7] = &[0x001, 0x003, 0x011, 0x013, 0x015, 0x017, 0x029];
const NEW_OUTPUTS: &[u16; 7] = &[0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];

const fn model(id: u16, name: &'static str, fans: usize, outputs: &'static [u16; 7]) -> Model {
    let mask = if id & 0xF == 0 { 0xFFF0 } else { 0xFFFF };
    Model { id, mask, name, fans, outputs }
}

/// Others of this maker work differently.
const MODELS: [Model; 11] = [
    model(0xC560, "NCT6779D", 5, OLD_OUTPUTS),
    model(0xC803, "NCT6791D", 6, OLD_OUTPUTS),
    model(0xC911, "NCT6792D", 6, OLD_OUTPUTS),
    model(0xC913, "NCT6792D-A", 6, OLD_OUTPUTS),
    model(0xD121, "NCT6793D", 6, OLD_OUTPUTS),
    model(0xD352, "NCT6795D", 6, OLD_OUTPUTS),
    model(0xD423, "NCT6796D", 6, OLD_OUTPUTS),
    model(0xD42A, "NCT6796D-R", 7, OLD_OUTPUTS),
    model(0xD42B, "NCT6798D", 7, NEW_OUTPUTS),
    model(0xD451, "NCT6797D", 7, NEW_OUTPUTS),
    model(0xD802, "NCT6799D", 7, NEW_OUTPUTS),
];

/// Boards where the control of the fans was checked, with their chip. All others are only read.
const BOARDS: [(&str, &str, u16); 1] = [("ASRock", "B550M Legendary", 0xD42A)];

const VENDOR: u16 = 0x5CA3;
const COUNTERS: [u16; 7] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
/// High half: 0 for a fixed speed, others for the programs of the BIOS. Low half: a tolerance.
const MODES: [u16; 7] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];
const COMMANDS: [u16; 7] = [0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09];
/// The sensor of the board, SYSTIN.
const BOARD_CELSIUS: u16 = 0x490;

/// How a fan was before it was taken, and what was asked of it.
struct Taken {
    mode: u8,
    command: u8,
    asked: u8,
}

pub struct Chip<P: Ports> {
    ports: P,
    journal: Rc<dyn Journal>,
    model: &'static Model,
    id: u16,
    config: u16,
    base: u16,
    writable: bool,
    taken: [Option<Taken>; 7],
}

/// The maker and name of the motherboard.
pub type Board<'a> = (&'a str, &'a str);

/// Looks for a known chip. Nothing is written to others, besides the key that opens their
/// configuration for reading and the one that closes it.
pub fn detect<P: Ports>(
    ports: P,
    board: Board,
    journal: Rc<dyn Journal>,
    notes: &mut Vec<String>,
) -> Result<Option<Chip<P>>> {
    detect_among(&BOARDS, ports, board, journal, notes)
}

fn detect_among<P: Ports>(
    boards: &[(&str, &str, u16)],
    mut ports: P,
    board: Board,
    journal: Rc<dyn Journal>,
    notes: &mut Vec<String>,
) -> Result<Option<Chip<P>>> {
    let _alone = CONFIGURATION.lock().unwrap_or_else(PoisonError::into_inner);
    ensure!(ports.reserve(LONG_WAIT), "another program keeps the chip of the motherboard busy");
    let found = find(&mut ports, notes);
    ports.free();
    let Some((model, id, config, base)) = found? else { return Ok(None) };
    let writable = boards.iter().any(|&(maker, name, chip)| {
        maker.eq_ignore_ascii_case(board.0) && name.eq_ignore_ascii_case(board.1) && chip == id
    });
    notes.push(format!("{} ({id:04X}) at {base:04X}, {} {}", model.name, board.0, board.1));
    let taken = Default::default();
    Ok(Some(Chip { ports, journal, model, id, config, base, writable, taken }))
}

type Found = (&'static Model, u16, u16, u16);

fn find(ports: &mut impl Ports, notes: &mut Vec<String>) -> Result<Option<Found>> {
    for (slot, config) in [(0, 0x2E), (1, 0x4E)] {
        ports.select(slot)?;
        open(ports, config)?;
        let result = identify(ports, config, notes);
        close(ports, config)?;
        if let Some((model, id, base)) = result? {
            return Ok(Some((model, id, config, base)));
        }
    }
    Ok(None)
}

fn identify(
    ports: &mut impl Ports,
    config: u16,
    notes: &mut Vec<String>,
) -> Result<Option<(&'static Model, u16, u16)>> {
    let id = config_word(ports, config, 0x20)?;
    let Some(model) = MODELS.iter().find(|m| m.id == id & m.mask) else {
        if id != 0 && id != 0xFFFF {
            notes.push(format!("Unknown chip {id:04X} at {config:02X}"));
        }
        return Ok(None);
    };
    ports.open_ranges()?;
    ports.write(config, 0x07)?;
    ports.write(config + 1, 0x0B)?; // the part with the fans
    let base = config_word(ports, config, 0x60)?;
    ensure!(base == config_word(ports, config, 0x60)?, "the chip does not tell where its fans are");
    let base = base & 0xFFF8;
    ensure!((0x100..0xFFF8).contains(&base), "the fans of the {} are turned off", model.name);
    unlock(ports, config)?;
    Ok(Some((model, id, base)))
}

fn open(ports: &mut impl Ports, config: u16) -> Result<()> {
    ports.write(config, 0x87)?;
    ports.write(config, 0x87)
}

fn close(ports: &mut impl Ports, config: u16) -> Result<()> {
    ports.write(config, 0xAA)
}

fn config_byte(ports: &mut impl Ports, config: u16, register: u8) -> Result<u8> {
    ports.write(config, register)?;
    ports.read(config + 1)
}

fn config_word(ports: &mut impl Ports, config: u16, register: u8) -> Result<u16> {
    let high = config_byte(ports, config, register)?;
    Ok(u16::from_be_bytes([high, config_byte(ports, config, register + 1)?]))
}

/// Some BIOSes hide the readings. This only makes them visible.
fn unlock(ports: &mut impl Ports, config: u16) -> Result<()> {
    let options = config_byte(ports, config, 0x28)?;
    if options & 0x10 != 0 {
        ports.write(config, 0x28)?;
        ports.write(config + 1, options & !0x10)?;
    }
    Ok(())
}

impl<P: Ports> Chip<P> {
    /// The upper half of a register selects its bank.
    fn read(&mut self, register: u16) -> Result<u8> {
        let [bank, register] = register.to_be_bytes();
        self.ports.write(self.base + 5, 0x4E)?;
        self.ports.write(self.base + 6, bank)?;
        self.ports.write(self.base + 5, register)?;
        self.ports.read(self.base + 6)
    }

    fn write(&mut self, register: u16, value: u8) -> Result<()> {
        let [bank, register] = register.to_be_bytes();
        self.ports.write(self.base + 5, 0x4E)?;
        self.ports.write(self.base + 6, bank)?;
        self.ports.write(self.base + 5, register)?;
        self.ports.write(self.base + 6, value)
    }

    fn answers(&mut self) -> Result<bool> {
        Ok(u16::from_be_bytes([self.read(0x804F)?, self.read(0x004F)?]) == VENDOR)
    }

    /// Runs `action` alone and only while the chip still is what it was. After sleep it can be
    /// locked again.
    fn with<T>(
        &mut self,
        wait: Duration,
        insist: bool,
        action: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let reserved = self.ports.reserve(wait);
        ensure!(reserved || insist, "another program keeps the chip busy");
        let result = self.confirm().and_then(|()| action(self));
        if reserved {
            self.ports.free();
        }
        result
    }

    fn confirm(&mut self) -> Result<()> {
        if self.answers()? {
            return Ok(());
        }
        let Ok(_alone) = CONFIGURATION.try_lock() else { bail!("the chip is being used") };
        let (ports, config) = (&mut self.ports, self.config);
        open(ports, config)?;
        let result = config_word(ports, config, 0x20).and_then(|id| {
            ensure!(id == self.id, "the chip does not answer");
            unlock(ports, config)
        });
        close(ports, config)?;
        result?;
        ensure!(self.answers()?, "the chip does not answer");
        Ok(())
    }

    fn fan_id(&self, fan: usize) -> String {
        format!("{}:{}", self.model.name.to_lowercase(), fan + 1)
    }

    fn rpm(&mut self, fan: usize) -> Result<Option<u32>> {
        let high = self.read(COUNTERS[fan])?;
        let low = self.read(COUNTERS[fan] + 1)?;
        Ok(match u32::from(high) << 5 | u32::from(low & 0x1F) {
            0x1FFF => Some(0),
            count @ 0x15.. => Some(1_350_000 / count),
            _ => None,
        })
    }

    fn take(&mut self, fan: usize, asked: u8) -> Result<()> {
        if self.taken[fan].is_none() {
            let (mode, command) = (self.read(MODES[fan])?, self.read(COMMANDS[fan])?);
            // First, so that a fan is never taken without a way back.
            self.journal.note(&self.fan_id(fan), &[mode, command])?;
            self.taken[fan] = Some(Taken { mode, command, asked });
        }
        let Some(taken) = &mut self.taken[fan] else { unreachable!() };
        taken.asked = asked;
        let fixed = taken.mode & 0x0F;
        self.write(MODES[fan], fixed)?;
        self.write(COMMANDS[fan], asked)?;
        ensure!(self.is_as_set(fan)?, "the chip did not keep the speed");
        Ok(())
    }

    fn is_as_set(&mut self, fan: usize) -> Result<bool> {
        let Some(Taken { mode, asked, .. }) = self.taken[fan] else { return Ok(false) };
        Ok(self.read(MODES[fan])? == mode & 0x0F && self.read(COMMANDS[fan])? == asked)
    }

    fn give_back(&mut self, fan: usize) -> Result<()> {
        let Some(Taken { mode, command, .. }) = self.taken[fan] else { return Ok(()) };
        self.write(MODES[fan], mode)?;
        self.write(COMMANDS[fan], command)?;
        ensure!(self.read(MODES[fan])? == mode, "the chip did not go back");
        self.taken[fan] = None;
        self.journal.forget(&self.fan_id(fan));
        Ok(())
    }
}

impl<P: Ports> Bank for Chip<P> {
    fn fans(&self) -> Vec<FanInfo> {
        let fan = |at| FanInfo {
            id: self.fan_id(at),
            // Which connector it is differs from board to board.
            name: format!("Motherboard fan {}", at + 1),
            minimum: MINIMUM,
            guard: crate::CPU.into(),
            writable: self.writable,
        };
        (0..self.model.fans).map(fan).collect()
    }

    fn sensors(&self) -> Vec<SensorInfo> {
        vec![SensorInfo { id: "board".into(), name: "Motherboard".into(), limit: None }]
    }

    fn celsius(&mut self, _: usize) -> Option<f32> {
        let read = self.with(WAIT, false, |chip| chip.read(BOARD_CELSIUS)).ok()?;
        // An open sensor reads as 0, or as something no board survives.
        (1..=125).contains(&read).then_some(f32::from(read))
    }

    fn speed(&mut self, fan: usize) -> Result<Speed> {
        self.with(WAIT, false, |chip| {
            let percent = (u32::from(chip.read(chip.model.outputs[fan])?) * 100 + 127) / 255;
            Ok(Speed { rpm: chip.rpm(fan)?, percent: Some(percent as u8) })
        })
    }

    fn set(&mut self, fan: usize, percent: u8) -> Result<()> {
        ensure!(self.writable && fan < self.model.fans, "this fan is only read");
        let asked = (u32::from(percent.clamp(MINIMUM, 100)) * 255).div_ceil(100) as u8;
        self.with(WAIT, false, |chip| chip.take(fan, asked))
    }

    fn holds(&mut self, fan: usize) -> Result<bool> {
        self.with(WAIT, false, |chip| chip.is_as_set(fan))
    }

    fn release(&mut self, fan: usize) -> Result<()> {
        if self.taken[fan].is_none() {
            return Ok(());
        }
        self.with(LONG_WAIT, true, |chip| chip.give_back(fan))
    }

    fn recover(&mut self) -> Result<()> {
        for fan in 0..self.model.fans {
            if let Some(&[mode, command]) = self.journal.noted(&self.fan_id(fan)).as_deref() {
                self.taken[fan] = Some(Taken { mode, command, asked: 0 });
                self.release(fan)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "nct_tests.rs"]
mod tests;
