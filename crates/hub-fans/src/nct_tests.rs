//! The whole way from a rule to the registers of a simulated chip, with every failure.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::MutexGuard;
use std::time::Instant;

use hub_core::{CurvePoint, FanFault, FanMode, FanReport, FanRule, FanState};

use super::*;
use crate::control::{Controller, LEASE, TICK};

const BASE: u16 = 0x290;
const TEST_BOARDS: [(&str, &str, u16); 1] = [("ASRock", "Test", 0xD42B)];
const BOARD: Board = ("ASRock", "Test");
/// What the BIOS chose for fan 2.
const BIOS: [u8; 2] = [0x43, 0x66];

/// `CONFIGURATION` is one for the process, and a chip that is locked again does not wait for it.
/// Tests with a chip run one by one, or they would find it taken by each other.
fn alone() -> MutexGuard<'static, ()> {
    static TESTS: Mutex<()> = Mutex::new(());
    TESTS.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Chipset {
    id: u16,
    slot: u8,
    /// Of the configuration: opened with 87 87, closed with AA.
    keys: u8,
    register: u8,
    config: HashMap<u8, u8>,
    ranges: bool,
    index: u8,
    bank: u8,
    registers: HashMap<u16, u8>,
    /// Changes of registers of the chip, without the selection of banks.
    written: Vec<(u16, u8)>,
    config_written: Vec<(u8, u8)>,
    reserved: bool,
    busy: bool,
    gone: bool,
    ignores_writes: bool,
    blocked_fan: bool,
}

#[derive(Clone, Default)]
struct Sim(Rc<RefCell<Chipset>>);

impl Chipset {
    fn new(id: u16) -> Self {
        let mut chip = Self { id, ..Default::default() };
        chip.config.extend([(0x28, 0x10), (0x60, (BASE >> 8) as u8), (0x61, BASE as u8)]);
        chip.registers.extend([(0x804F, 0x5C), (0x004F, 0xA3), (0x490, 34)]);
        for fan in 0..7 {
            chip.registers.extend([(MODES[fan], BIOS[0]), (COMMANDS[fan], BIOS[1])]);
        }
        chip
    }

    fn locked(&self) -> bool {
        self.config[&0x28] & 0x10 != 0
    }

    fn duty(&self, fan: usize) -> u8 {
        // On its own the chip runs at 40%, whatever the command says.
        if self.registers[&MODES[fan]] >> 4 == 0 { self.registers[&COMMANDS[fan]] } else { 102 }
    }

    fn get(&self, register: u16) -> u8 {
        if self.gone || self.locked() {
            return 0xFF;
        }
        if let Some(fan) = NEW_OUTPUTS.iter().position(|r| *r == register) {
            return self.duty(fan);
        }
        if let Some(fan) = COUNTERS.iter().position(|r| *r == register & !1) {
            let rpm = if self.blocked_fan || fan > 2 { 0 } else { u32::from(self.duty(fan)) * 8 };
            let count = 1_350_000_u32.checked_div(rpm).unwrap_or(0x1FFF).min(0x1FFF);
            return if register & 1 == 0 { (count >> 5) as u8 } else { (count & 0x1F) as u8 };
        }
        self.registers.get(&register).copied().unwrap_or(0)
    }
}

impl Ports for Sim {
    fn reserve(&mut self, _: Duration) -> bool {
        let mut chip = self.0.borrow_mut();
        assert!(!chip.reserved, "reserved twice");
        chip.reserved = !chip.busy;
        chip.reserved
    }
    fn free(&mut self) {
        assert!(std::mem::take(&mut self.0.borrow_mut().reserved));
    }
    fn select(&mut self, slot: u8) -> Result<()> {
        let mut chip = self.0.borrow_mut();
        (chip.slot, chip.ranges) = (slot, false);
        Ok(())
    }
    fn open_ranges(&mut self) -> Result<()> {
        let mut chip = self.0.borrow_mut();
        assert_eq!(chip.keys, 2);
        chip.ranges = true;
        Ok(())
    }
    fn read(&mut self, port: u16) -> Result<u8> {
        let chip = self.0.borrow();
        let id = chip.id.to_be_bytes();
        Ok(match port {
            0x2F if chip.slot == 0 && chip.keys == 2 => match chip.register {
                0x20 => id[0],
                0x21 => id[1],
                other => chip.config.get(&other).copied().unwrap_or(0),
            },
            0x2F | 0x4F => 0xFF,
            _ if chip.ranges && port == BASE + 6 => {
                chip.get(u16::from_be_bytes([chip.bank, chip.index]))
            }
            _ => bail!("port {port:X} is not open"),
        })
    }
    fn write(&mut self, port: u16, value: u8) -> Result<()> {
        let mut chip = self.0.borrow_mut();
        match (port, value) {
            (0x4E | 0x4F, _) => {}
            (0x2E, 0xAA) => chip.keys = 0,
            (0x2E, 0x87) if chip.keys < 2 => chip.keys += 1,
            (0x2E, _) => chip.register = value,
            (0x2F, _) => {
                assert_eq!(chip.keys, 2, "the configuration is closed");
                let register = chip.register;
                chip.config.insert(register, value);
                chip.config_written.push((register, value));
            }
            _ if chip.ranges && port == BASE + 5 => chip.index = value,
            _ if chip.ranges && port == BASE + 6 => {
                if chip.index == 0x4E {
                    chip.bank = value;
                } else {
                    let register = u16::from_be_bytes([chip.bank, chip.index]);
                    chip.written.push((register, value));
                    if !chip.gone && !chip.ignores_writes && !chip.locked() {
                        chip.registers.insert(register, value);
                    }
                }
            }
            _ => bail!("port {port:X} is not open"),
        }
        Ok(())
    }
}

#[derive(Default)]
struct Notes {
    entries: RefCell<HashMap<String, Vec<u8>>>,
    full: Cell<bool>,
}

impl Journal for Notes {
    fn note(&self, id: &str, original: &[u8]) -> Result<()> {
        ensure!(!self.full.get(), "no place for notes");
        self.entries.borrow_mut().insert(id.into(), original.into());
        Ok(())
    }
    fn noted(&self, id: &str) -> Option<Vec<u8>> {
        self.entries.borrow().get(id).cloned()
    }
    fn forget(&self, id: &str) {
        self.entries.borrow_mut().remove(id);
    }
}

/// The temperature of the processor.
struct Heat(Rc<Cell<Option<f32>>>);

impl Bank for Heat {
    fn sensors(&self) -> Vec<SensorInfo> {
        vec![SensorInfo { id: "cpu".into(), name: "Processor".into(), limit: Some(90) }]
    }
    fn celsius(&mut self, _: usize) -> Option<f32> {
        self.0.get()
    }
}

struct Lab {
    chip: Sim,
    notes: Rc<Notes>,
    heat: Rc<Cell<Option<f32>>>,
    fans: Controller,
    now: Instant,
    /// Last, because the controller still uses the chip when it ends.
    _alone: MutexGuard<'static, ()>,
}

const FAN: &str = "nct6798d:2";

fn rule(mode: FanMode) -> Vec<FanRule> {
    vec![FanRule { id: FAN.into(), mode }]
}

fn curve(points: &[(u8, u8)]) -> Vec<FanRule> {
    let points = points.iter().map(|&(celsius, percent)| CurvePoint { celsius, percent }).collect();
    rule(FanMode::Curve { sensor: "cpu".into(), points })
}

fn controller(chip: &Sim, notes: &Rc<Notes>, heat: &Rc<Cell<Option<f32>>>) -> Controller {
    let mut said = Vec::new();
    let bank = detect_among(&TEST_BOARDS, chip.clone(), BOARD, notes.clone(), &mut said);
    let bank = bank.unwrap().unwrap();
    Controller::new(vec![Box::new(bank), Box::new(Heat(heat.clone()))], said, Instant::now())
}

impl Lab {
    fn new() -> Self {
        let _alone = alone();
        let chip = Sim(Rc::new(RefCell::new(Chipset::new(0xD42B))));
        let notes = Rc::new(Notes::default());
        let heat = Rc::new(Cell::new(Some(50.)));
        let fans = controller(&chip, &notes, &heat);
        Self { chip, notes, heat, fans, now: Instant::now(), _alone }
    }

    /// One tick later, with the agent still there.
    fn step(&mut self, rules: &[FanRule]) -> FanState {
        self.now += TICK;
        self.fans.control(rules, self.now).unwrap();
        self.state()
    }

    fn report(&mut self) -> FanReport {
        self.fans.report()
    }

    fn state(&mut self) -> FanState {
        self.report().fans.into_iter().find(|f| f.id == FAN).unwrap().state
    }

    fn registers(&self) -> [u8; 2] {
        let chip = self.chip.0.borrow();
        [chip.registers[&MODES[1]], chip.registers[&COMMANDS[1]]]
    }

    fn percent(&self) -> u32 {
        u32::from(self.registers()[1]) * 100 / 255
    }

    fn is_with_the_bios(&self) -> bool {
        self.registers() == BIOS && self.notes.entries.borrow().is_empty()
    }
}

#[test]
fn reads_without_changing_a_fan() {
    let mut lab = Lab::new();
    let report = lab.report();
    let fan = &report.fans[1];
    assert_eq!((report.fans.len(), &*fan.id), (7, FAN));
    assert_eq!((fan.percent, fan.state), (Some(40), FanState::Auto));
    assert!(fan.rpm.is_some_and(|rpm| (815..=818).contains(&rpm)), "{fan:?}");
    assert_eq!(report.fans[5].rpm, Some(0), "nothing connected");
    let sensors: Vec<_> = report.sensors.iter().map(|s| (&*s.id, s.celsius)).collect();
    assert_eq!(sensors, [("board", Some(34)), ("cpu", Some(50))]);
    let chip = lab.chip.0.borrow();
    assert_eq!(chip.written, []);
    // The part with the fans was selected, and its readings unlocked.
    assert_eq!(chip.config_written, [(0x07, 0x0B), (0x28, 0)]);
    assert_eq!(chip.keys, 0, "the configuration was closed");
}

#[test]
fn never_changes_unknown_chips() {
    let _alone = alone();
    for id in [0x8688, 0xD592, 0xD806, 0, 0xFFFF] {
        let chip = Sim(Rc::new(RefCell::new(Chipset::new(id))));
        let mut said = Vec::new();
        let found =
            detect_among(&TEST_BOARDS, chip.clone(), BOARD, Rc::new(Notes::default()), &mut said);
        assert!(found.unwrap().is_none());
        assert_eq!(said.len(), usize::from(id != 0 && id != 0xFFFF), "{said:?}");
        let chip = chip.0.borrow();
        assert!(chip.written.is_empty() && chip.config_written.is_empty() && !chip.ranges);
        assert_eq!(chip.keys, 0);
    }
}

#[test]
fn only_reads_on_unknown_boards() {
    let _alone = alone();
    for (board, id) in [(("ASRock", "Other"), 0xD42B), (BOARD, 0xD451)] {
        let chip = Sim(Rc::new(RefCell::new(Chipset::new(id))));
        let notes = Rc::new(Notes::default());
        let mut bank = detect_among(&TEST_BOARDS, chip.clone(), board, notes, &mut Vec::new())
            .unwrap()
            .unwrap();
        assert!(bank.fans().iter().all(|f| !f.writable));
        assert!(bank.set(1, 80).is_err());
        let heat = Heat(Rc::new(Cell::new(Some(50.))));
        let now = Instant::now();
        let mut fans = Controller::new(vec![Box::new(bank), Box::new(heat)], Vec::new(), now);
        let id = fans.report().fans[1].id.clone();
        fans.control(&[FanRule { id, mode: FanMode::Fixed(80) }], now).unwrap();
        assert!(!fans.is_busy());
        assert_eq!(fans.report().fans[1].state, FanState::ReadOnly);
        assert_eq!(chip.0.borrow().written, []);
    }
}

#[test]
fn takes_a_fan_and_gives_it_back() {
    let mut lab = Lab::new();
    assert_eq!(lab.step(&rule(FanMode::Fixed(70))), FanState::Controlled);
    // Fixed, with the tolerance of the BIOS.
    assert_eq!((lab.registers()[0], lab.percent()), (0x03, 70));
    assert_eq!(lab.notes.noted(FAN), Some(BIOS.into()));
    let written = lab.chip.0.borrow().written.len();
    lab.step(&rule(FanMode::Fixed(70)));
    assert_eq!(lab.chip.0.borrow().written.len(), written, "written only when it changes");
    let others = |&(r, _): &(u16, u8)| r != MODES[1] && r != COMMANDS[1];
    assert!(!lab.chip.0.borrow().written.iter().any(others), "other fans are left alone");
    assert_eq!(lab.step(&[]), FanState::Auto);
    assert!(lab.is_with_the_bios() && !lab.fans.is_busy());
}

#[test]
fn never_slower_than_the_minimum() {
    let mut lab = Lab::new();
    lab.step(&rule(FanMode::Fixed(0)));
    assert_eq!(lab.percent(), 30);
    lab.step(&curve(&[(20, 0), (60, 10)]));
    assert_eq!(lab.percent(), 30);
}

#[test]
fn refuses_wrong_rules_without_changing_anything() {
    let mut lab = Lab::new();
    lab.step(&rule(FanMode::Fixed(50)));
    let now = lab.now;
    assert!(lab.fans.control(&curve(&[(60, 90), (70, 30)]), now).is_err());
    assert_eq!((lab.state(), lab.percent()), (FanState::Controlled, 50));
}

#[test]
fn follows_the_curve_and_slows_down_late() {
    let mut lab = Lab::new();
    let rules = curve(&[(40, 40), (60, 60), (80, 80)]);
    let mut at = |celsius| {
        lab.heat.set(Some(celsius));
        lab.step(&rules);
        lab.percent()
    };
    assert_eq!([50., 70., 69., 67., 60., 61.].map(&mut at), [50, 70, 70, 70, 63, 63]);
}

#[test]
fn runs_at_full_speed_when_too_hot() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    lab.heat.set(Some(90.));
    assert_eq!((lab.step(&rules), lab.percent()), (FanState::TooHot, 100));
    lab.heat.set(Some(86.));
    assert_eq!((lab.step(&rules), lab.percent()), (FanState::TooHot, 100));
    lab.heat.set(Some(84.));
    assert_eq!((lab.step(&rules), lab.percent()), (FanState::Controlled, 40));
}

#[test]
fn gives_back_without_a_temperature() {
    let mut lab = Lab::new();
    // Also when the speed does not depend on it: the limit does.
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    lab.heat.set(None);
    assert_eq!([lab.step(&rules), lab.step(&rules)], [FanState::Controlled; 2]);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::SensorLost));
    assert!(lab.is_with_the_bios());
    lab.heat.set(Some(50.));
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::SensorLost), "not at once");
    lab.now += Duration::from_secs(60);
    assert_eq!(lab.step(&rules), FanState::Controlled);

    drop(lab);
    let mut lab = Lab::new();
    lab.heat.set(None);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::SensorLost));
    let points =
        vec![CurvePoint { celsius: 40, percent: 40 }, CurvePoint { celsius: 60, percent: 60 }];
    lab.heat.set(Some(50.));
    let unknown = rule(FanMode::Curve { sensor: "nothing".into(), points });
    assert_eq!(lab.step(&unknown), FanState::Fault(FanFault::SensorLost));
    assert_eq!(lab.chip.0.borrow().written, [], "never taken");
}

#[test]
fn gives_back_when_the_agent_falls_silent() {
    let mut lab = Lab::new();
    lab.step(&rule(FanMode::Fixed(40)));
    lab.fans.tick(lab.now + LEASE - TICK);
    assert_eq!(lab.state(), FanState::Controlled);
    lab.fans.tick(lab.now + LEASE);
    assert!(lab.is_with_the_bios() && !lab.fans.is_busy());
}

#[test]
fn gives_back_before_sleep() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    assert!(lab.fans.sleep(lab.now));
    assert!(lab.is_with_the_bios());
    assert_eq!(lab.step(&rules), FanState::Auto, "still falling asleep");
    // The BIOS locks the chip and sets its own values while it wakes up.
    lab.chip.0.borrow_mut().config.insert(0x28, 0x10);
    lab.chip.0.borrow_mut().registers.insert(MODES[1], 0x12);
    lab.now += Duration::from_secs(3600);
    assert_eq!((lab.step(&rules), lab.percent()), (FanState::Controlled, 40));
    lab.step(&[]);
    assert_eq!(lab.registers(), [0x12, BIOS[1]], "the newer values");
}

#[test]
fn gives_back_when_it_ends_or_panics() {
    let mut lab = Lab::new();
    lab.step(&rule(FanMode::Fixed(40)));
    let Lab { chip, notes, heat, fans, now, _alone } = lab;
    drop(fans);
    assert_eq!(chip.0.borrow().registers[&MODES[1]], BIOS[0]);
    let mut fans = controller(&chip, &notes, &heat);
    let result = catch_unwind(AssertUnwindSafe(move || {
        fans.control(&rule(FanMode::Fixed(40)), now).unwrap();
        panic!("a mistake");
    }));
    assert!(result.is_err());
    assert_eq!(chip.0.borrow().registers[&MODES[1]], BIOS[0]);
    assert!(notes.entries.borrow().is_empty());
}

#[test]
fn a_new_run_gives_back_what_a_killed_one_left() {
    let mut lab = Lab::new();
    lab.step(&rule(FanMode::Fixed(40)));
    let Lab { chip, notes, heat, fans, now, _alone } = lab;
    std::mem::forget(fans);
    assert_eq!(chip.0.borrow().registers[&MODES[1]], 0x03);
    // At first the chip does not listen.
    chip.0.borrow_mut().ignores_writes = true;
    let mut fans = controller(&chip, &notes, &heat);
    assert!(fans.is_busy() && notes.noted(FAN).is_some());
    chip.0.borrow_mut().ignores_writes = false;
    fans.tick(now + TICK);
    assert!(!fans.is_busy() && notes.entries.borrow().is_empty());
    let chip = chip.0.borrow();
    assert_eq!([chip.registers[&MODES[1]], chip.registers[&COMMANDS[1]]], BIOS);
}

#[test]
fn gives_back_a_fan_that_stopped() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    lab.step(&rules);
    lab.chip.0.borrow_mut().blocked_fan = true;
    assert_eq!([lab.step(&rules), lab.step(&rules)], [FanState::Controlled; 2]);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::Stopped));
    assert!(lab.is_with_the_bios());
    lab.chip.0.borrow_mut().blocked_fan = false;
    lab.now += Duration::from_secs(3600);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::Stopped), "until a new choice");
    assert_eq!(lab.step(&rule(FanMode::Fixed(60))), FanState::Controlled);
}

#[test]
fn does_not_fight_with_another_program() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    lab.chip.0.borrow_mut().registers.insert(COMMANDS[1], 200);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::Changed));
    assert!(lab.is_with_the_bios());
}

#[test]
fn gives_up_on_a_chip_that_keeps_nothing() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.chip.0.borrow_mut().ignores_writes = true;
    assert_eq!([lab.step(&rules), lab.step(&rules)], [FanState::Auto; 2]);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::Refused));
    assert!(lab.is_with_the_bios());
}

#[test]
fn takes_nothing_that_it_could_not_give_back() {
    let mut lab = Lab::new();
    lab.notes.full.set(true);
    lab.step(&rule(FanMode::Fixed(40)));
    assert_eq!(lab.chip.0.borrow().written, []);
}

#[test]
fn a_busy_chip_is_waited_for_but_not_at_the_end() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    lab.chip.0.borrow_mut().busy = true;
    lab.step(&rules);
    assert_eq!(lab.step(&rules), FanState::Controlled);
    assert_eq!(lab.step(&rules), FanState::Fault(FanFault::SensorLost));
    assert!(lab.is_with_the_bios(), "given back even so");
}

#[test]
fn keeps_trying_when_the_chip_is_gone() {
    let mut lab = Lab::new();
    let rules = rule(FanMode::Fixed(40));
    lab.step(&rules);
    lab.chip.0.borrow_mut().gone = true;
    for _ in 0..3 {
        lab.step(&rules);
    }
    assert!(!lab.fans.release_all() && lab.fans.is_busy());
    assert!(lab.notes.noted(FAN).is_some());
    lab.chip.0.borrow_mut().gone = false;
    lab.fans.tick(lab.now);
    assert!(lab.is_with_the_bios() && !lab.fans.is_busy());
}
