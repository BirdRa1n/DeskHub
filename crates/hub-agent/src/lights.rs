//! Applies the chosen lights, on one thread that sleeps unless an effect is moving.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use hub_core::{
    Effect, HidInfo, LightStatus, Lighting, Lights, Part, Path, Rgb, Supported, Zone, frame,
    nearest,
};
use hub_drivers::{Light, LightDriver, light_driver_for};
use hub_transport::HidTransport;

/// 20 frames per second.
const FRAME: Duration = Duration::from_millis(50);
/// Quiet time before a device that remembers its lights is written to: only the last of
/// several quick changes counts.
const QUIET: Duration = Duration::from_millis(600);
/// For the computer to be ready after sleep.
const WAKE: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(30);
/// How often to look for other programs while an effect is moving.
const LOOK: Duration = Duration::from_secs(30);

/// A connected device with lights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    /// Empty for a part.
    pub info: HidInfo,
    /// Another process reaches it. `info` then only tells its runs apart.
    pub part: Option<Part>,
    /// Whether it can be reached now: a controller can be listed while it is off.
    pub online: bool,
    pub battery: Option<u8>,
}

#[derive(Clone)]
pub enum Command {
    Targets(Vec<Target>),
    /// The user chose lights for this device.
    Changed(String),
    /// The user chose lights for all devices.
    AllChanged,
    /// Devices are somewhere else on the desk.
    Moved,
    /// Try again where it did not work.
    Retry,
    /// The computer slept, and what does not remember its lights may have lost them.
    Resumed,
    Locked(bool),
}

/// What the user chose, and whether the device already remembers it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choice {
    pub lighting: Option<Lighting>,
    pub sent: bool,
    /// One effect for all devices, not chosen for this one.
    pub shared: bool,
}

pub trait Host {
    fn choice(&self, id: &str) -> Choice;
    fn mark_sent(&self, id: &str, lighting: Lighting);
    fn rival(&self, rivals: &[(&str, &str)]) -> Option<String>;
    /// The way of the shared effect through this device.
    fn path(&self, id: &str) -> Option<Path>;
    /// Lights a device that another process reaches.
    fn light_part(&self, id: &str, lighting: &Lighting) -> Result<()>;
    /// Sends it one color for each LED.
    fn show_part(&self, id: &str, colors: &[Rgb]) -> Result<()>;
}

/// How a device is controlled.
enum Control {
    Hid(&'static dyn LightDriver),
    Part(Part),
}

impl Control {
    fn of(target: &Target) -> Option<Self> {
        match &target.part {
            Some(part) => Some(Self::Part(part.clone())),
            None => light_driver_for(&target.info).map(Self::Hid),
        }
    }

    fn effects(&self) -> Vec<Supported> {
        match self {
            Self::Hid(driver) => driver.effects(),
            Self::Part(part) => part.effects.clone(),
        }
    }

    /// Runs the effects itself.
    fn is_onboard(&self) -> bool {
        match self {
            Self::Hid(driver) => driver.onboard(),
            Self::Part(part) => !part.streams,
        }
    }

    /// Still has its lights after it was off.
    fn remembers(&self) -> bool {
        match self {
            Self::Hid(driver) => driver.onboard(),
            Self::Part(part) => part.remembers,
        }
    }

    fn rivals(&self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Hid(driver) => driver.rivals(),
            Self::Part(_) => &[],
        }
    }
}

struct Unit {
    target: Target,
    control: Control,
    choice: Choice,
    /// The choice as this device can show it.
    lighting: Option<Lighting>,
    zones: Vec<Zone>,
    status: LightStatus,
    /// Open only while an effect is moving.
    light: Option<Box<dyn Light>>,
    last: Vec<Rgb>,
    started: Instant,
    looked: Option<Instant>,
    due: Option<Instant>,
}

#[derive(Default)]
pub struct Engine {
    units: Vec<Unit>,
    locked: bool,
    /// Start of the shared effects, the same for all devices.
    epoch: Option<Instant>,
}

impl Engine {
    pub fn handle(&mut self, command: Command, now: Instant, host: &dyn Host) {
        let epoch = *self.epoch.get_or_insert(now);
        match command {
            Command::Targets(targets) => self.set_targets(targets, now, epoch, host),
            Command::Changed(id) => {
                if let Some(unit) = self.units.iter_mut().find(|u| u.target.id == id) {
                    unit.choose(now, epoch, host);
                }
            }
            Command::AllChanged => {
                for unit in &mut self.units {
                    unit.choose(now, epoch, host);
                }
            }
            Command::Moved => {
                // Devices with their own effects do not see where they are.
                for unit in self.units.iter_mut().filter(|u| {
                    u.choice.shared && !u.control.is_onboard() && u.status == LightStatus::Applied
                }) {
                    unit.due = Some(now);
                }
            }
            Command::Retry => {
                for unit in &mut self.units {
                    if matches!(unit.status, LightStatus::InUse(_) | LightStatus::Failed(_)) {
                        unit.due = Some(now);
                    }
                }
            }
            Command::Resumed => {
                for unit in &mut self.units {
                    if !unit.control.remembers() && unit.status == LightStatus::Applied {
                        unit.last.clear();
                        unit.due = Some(now + WAKE);
                    }
                }
            }
            Command::Locked(locked) => {
                self.locked = locked;
                for unit in self.units.iter_mut().filter(|u| !locked && u.is_streaming()) {
                    unit.due = Some(now);
                }
            }
        }
    }

    fn set_targets(&mut self, targets: Vec<Target>, now: Instant, epoch: Instant, host: &dyn Host) {
        let mut old = std::mem::take(&mut self.units);
        for target in targets {
            let Some(control) = Control::of(&target) else { continue };
            let same = |u: &Unit| {
                let known = &u.target;
                known.id == target.id
                    && known.info.path == target.info.path
                    && known.part == target.part
            };
            let known = old.iter().position(same);
            let Some(at) = known else {
                let mut unit = Unit {
                    zones: target.part.as_ref().map_or_else(Vec::new, |p| p.zones.clone()),
                    target,
                    control,
                    choice: Choice::default(),
                    lighting: None,
                    status: LightStatus::Idle,
                    light: None,
                    last: Vec::new(),
                    started: now,
                    looked: None,
                    due: None,
                };
                unit.start(now, epoch, host);
                self.units.push(unit);
                continue;
            };
            let mut unit = old.swap_remove(at);
            let before = std::mem::replace(&mut unit.target, target);
            if before.online != unit.target.online {
                unit.start(now, epoch, host);
            } else if unit.target.online {
                let level = before.battery != unit.target.battery
                    && unit.lighting.is_some_and(|l| l.effect == Effect::Battery);
                if level || matches!(unit.status, LightStatus::InUse(_)) {
                    unit.due = Some(now);
                }
            }
            self.units.push(unit);
        }
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.units.iter().filter_map(|u| u.due).min()
    }

    pub fn tick(&mut self, transport: &dyn HidTransport, now: Instant, host: &dyn Host) {
        for unit in self.units.iter_mut().filter(|u| u.due.is_some_and(|due| due <= now)) {
            if self.locked && unit.is_streaming() {
                unit.due = None;
                continue;
            }
            unit.run(transport, now, host);
        }
    }

    pub fn lights(&self) -> Vec<(String, Lights)> {
        let lights = |u: &Unit| Lights {
            effects: u.control.effects(),
            onboard: u.control.is_onboard(),
            zones: u.zones.clone(),
            lighting: u.lighting,
            status: u.status.clone(),
        };
        self.units.iter().map(|u| (u.target.id.clone(), lights(u))).collect()
    }
}

impl Unit {
    /// Moved by this program, frame by frame.
    fn is_streaming(&self) -> bool {
        !self.control.is_onboard() && self.lighting.is_some_and(|l| l.effect.is_animated())
    }

    /// The device appeared, or went away while still listed.
    fn start(&mut self, now: Instant, epoch: Instant, host: &dyn Host) {
        self.light = None;
        self.last.clear();
        self.status = LightStatus::Idle;
        self.read_choice(epoch, host);
        let needed = self.lighting.is_some() && !(self.control.remembers() && self.choice.sent);
        self.due = (self.target.online && needed).then_some(now);
    }

    fn read_choice(&mut self, epoch: Instant, host: &dyn Host) {
        self.choice = host.choice(&self.target.id);
        self.lighting = self.choice.lighting;
        if self.choice.shared {
            self.lighting = self.lighting.map(|l| nearest(&self.control.effects(), l));
            self.started = epoch;
        }
    }

    fn choose(&mut self, now: Instant, epoch: Instant, host: &dyn Host) {
        let previous = self.lighting.map(|l| l.effect);
        self.read_choice(epoch, host);
        self.last.clear();
        if !self.choice.shared && self.lighting.map(|l| l.effect) != previous {
            self.started = now;
        }
        if self.lighting.is_none() {
            self.light = None;
            self.status = LightStatus::Idle;
        }
        let wait = if self.control.is_onboard() { QUIET } else { Duration::ZERO };
        let needed = self.target.online && self.lighting.is_some();
        self.due = needed.then_some(now + wait);
    }

    fn run(&mut self, transport: &dyn HidTransport, now: Instant, host: &dyn Host) {
        self.due = None;
        let Some(lighting) = self.lighting else { return };
        // A moving effect looks only now and then; everything else looks every time.
        if self.light.is_none() || self.looked.is_none_or(|at| now >= at + LOOK) {
            self.looked = Some(now);
            if let Some(name) = host.rival(self.control.rivals()) {
                self.light = None;
                self.last.clear();
                self.status = LightStatus::InUse(name);
                return;
            }
        }
        match self.send(transport, lighting, now, host) {
            Ok(()) => {
                self.status = LightStatus::Applied;
                if self.control.is_onboard()
                    && let Some(chosen) = self.choice.lighting
                {
                    host.mark_sent(&self.target.id, chosen);
                }
                if self.is_streaming() {
                    self.due = Some(now + FRAME);
                } else {
                    self.light = None;
                }
            }
            Err(error) => {
                self.light = None;
                self.last.clear();
                self.status = LightStatus::Failed(format!("{error:#}"));
                // Writing again and again could wear a device that remembers.
                self.due = (!self.control.is_onboard()).then_some(now + RETRY);
            }
        }
    }

    fn send(
        &mut self,
        transport: &dyn HidTransport,
        lighting: Lighting,
        now: Instant,
        host: &dyn Host,
    ) -> Result<()> {
        match &self.control {
            Control::Part(part) if !part.streams => return host.light_part(&part.id, &lighting),
            Control::Part(_) => {}
            Control::Hid(driver) => {
                if self.light.is_none() {
                    let light = driver.open(transport, &self.target.info)?;
                    self.zones = light.zones();
                    self.light = Some(light);
                }
                if let Some(light) = self.light.as_mut().filter(|_| driver.onboard()) {
                    return light.apply(&lighting);
                }
            }
        }
        let leds: usize = self.zones.iter().map(|z| usize::from(z.leds)).sum();
        let path = self.choice.shared.then(|| host.path(&self.target.id)).flatten();
        let position = |led: usize| match path {
            // Where each LED is inside the device is not known: they count as a row.
            Some(path) => path.at((led as f64 + 0.5) / leds as f64, 0.5),
            None => led as f64 / (leds - 1).max(1) as f64,
        };
        let positions: Vec<_> = (0..leds).map(position).collect();
        let seconds = now.saturating_duration_since(self.started).as_secs_f64();
        let next = frame(&lighting, self.target.battery, &positions, seconds);
        if next != self.last {
            match (&self.control, &mut self.light) {
                (Control::Part(part), _) => host.show_part(&part.id, &next)?,
                (_, light) => light.as_mut().context("the device is closed")?.write(&next)?,
            }
            self.last = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use anyhow::bail;
    use hub_core::{AlertRule, Bus, Desk, DeviceKind, DeviceState, Link, Place, Status};
    use hub_transport::HidDevice;

    use super::*;

    type Log = Rc<RefCell<Vec<Vec<u8>>>>;

    #[derive(Default)]
    struct Fake {
        log: Log,
        broken: Rc<Cell<bool>>,
        opened: Cell<usize>,
    }

    struct FakeDevice(Log, Rc<Cell<bool>>);

    impl HidTransport for Fake {
        fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
            unreachable!()
        }
        fn open(&self, _: &HidInfo) -> Result<Box<dyn HidDevice>> {
            self.opened.set(self.opened.get() + 1);
            Ok(Box::new(FakeDevice(self.log.clone(), self.broken.clone())))
        }
    }

    impl HidDevice for FakeDevice {
        fn send_feature(&self, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn get_feature(&self, _: &mut [u8]) -> Result<usize> {
            unreachable!()
        }
        fn write(&self, data: &[u8]) -> Result<()> {
            if self.1.get() {
                bail!("gone");
            }
            self.0.borrow_mut().push(data.to_vec());
            Ok(())
        }
        /// As the ASRock board: one zone, available, with one LED.
        fn read(&self, buf: &mut [u8], _: Duration) -> Result<usize> {
            buf.fill(0);
            buf[3] = self.0.borrow().last().unwrap()[3];
            buf[4] = 1;
            Ok(64)
        }
    }

    #[derive(Default)]
    struct FakeHost {
        choice: Cell<Choice>,
        rival: Cell<Option<&'static str>>,
        looks: Cell<usize>,
        /// What the helper was asked for, and whether it fails.
        helper: RefCell<(Vec<Effect>, bool)>,
        shown: RefCell<Vec<Vec<Rgb>>>,
        desk: RefCell<(Desk, Vec<DeviceState>)>,
    }

    impl Host for FakeHost {
        fn choice(&self, _: &str) -> Choice {
            self.choice.get()
        }
        fn mark_sent(&self, _: &str, _: Lighting) {
            self.choice.set(Choice { sent: true, ..self.choice.get() });
        }
        fn rival(&self, _: &[(&str, &str)]) -> Option<String> {
            self.looks.set(self.looks.get() + 1);
            self.rival.get().map(Into::into)
        }
        fn path(&self, id: &str) -> Option<Path> {
            let (desk, devices) = &*self.desk.borrow();
            desk.path(id, devices)
        }
        fn light_part(&self, id: &str, lighting: &Lighting) -> Result<()> {
            assert_eq!(id, "inside:memory");
            let (asked, fails) = &mut *self.helper.borrow_mut();
            asked.push(lighting.effect);
            if *fails { bail!("gone") } else { Ok(()) }
        }
        fn show_part(&self, id: &str, colors: &[Rgb]) -> Result<()> {
            assert_eq!(id, "usb:1234:abcd");
            self.shown.borrow_mut().push(colors.into());
            Ok(())
        }
    }

    impl FakeHost {
        fn choose(&self, effect: Effect) {
            let lighting = Lighting { effect, ..Default::default() };
            self.choice.set(Choice { lighting: Some(lighting), ..Default::default() });
        }
        fn share(&self, effect: Effect) {
            let lighting = Lighting { effect, ..Default::default() };
            self.choice.set(Choice { lighting: Some(lighting), sent: false, shared: true });
            self.desk.borrow_mut().0.shared = Some(lighting);
        }
    }

    fn pad() -> Target {
        let info = HidInfo {
            path: "pad".into(),
            vid: 0x054C,
            pid: 0x05C4,
            bus: Bus::Usb,
            usage_page: 1,
            usage: 5,
            ..Default::default()
        };
        Target { id: "x".into(), info, part: None, online: true, battery: Some(50) }
    }

    fn board() -> Target {
        let info = HidInfo { path: "b".into(), vid: 0x26CE, pid: 0x01A2, ..Default::default() };
        Target { id: "x".into(), info, part: None, online: true, battery: None }
    }

    struct Bench {
        engine: Engine,
        fake: Fake,
        host: FakeHost,
        now: Instant,
    }

    impl Bench {
        fn new(target: Target, host: FakeHost) -> Self {
            let mut bench = Self {
                engine: Engine::default(),
                fake: Fake::default(),
                host,
                now: Instant::now(),
            };
            bench.send(Command::Targets(vec![target]));
            bench
        }
        fn send(&mut self, command: Command) {
            self.engine.handle(command, self.now, &self.host);
            self.engine.tick(&self.fake, self.now, &self.host);
        }
        fn change(&mut self, effect: Effect) {
            self.host.choose(effect);
            self.send(Command::Changed("x".into()));
        }
        /// Runs what is due in this time.
        fn pass(&mut self, time: Duration) {
            let end = self.now + time;
            while let Some(due) = self.engine.next_due().filter(|due| *due <= end) {
                self.now = self.now.max(due);
                self.engine.tick(&self.fake, self.now, &self.host);
            }
            self.now = end;
        }
        fn writes(&self) -> usize {
            self.fake.log.borrow_mut().drain(..).count()
        }
        fn status(&self) -> LightStatus {
            self.engine.lights()[0].1.status.clone()
        }
    }

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn a_device_is_not_touched_before_the_user_chooses() {
        for target in [pad(), board()] {
            let mut bench = Bench::new(target, FakeHost::default());
            bench.pass(MINUTE);
            assert_eq!((bench.fake.opened.get(), bench.writes()), (0, 0));
        }
    }

    #[test]
    fn still_lights_are_sent_once_and_moving_ones_until_the_screen_locks() {
        let mut bench = Bench::new(pad(), FakeHost::default());
        bench.change(Effect::Static);
        bench.pass(MINUTE);
        assert_eq!((bench.writes(), bench.engine.next_due()), (1, None));

        bench.change(Effect::Rainbow);
        bench.pass(Duration::from_secs(10));
        let sent = bench.writes();
        assert!((150..=201).contains(&sent), "{sent}");
        assert_eq!(bench.fake.opened.get(), 2, "stays open while it moves");

        bench.send(Command::Locked(true));
        bench.pass(MINUTE);
        assert!(bench.writes() <= 1);
        assert_eq!(bench.engine.next_due(), None);
        bench.send(Command::Locked(false));
        assert_eq!(bench.writes(), 1);
    }

    #[test]
    fn a_board_that_remembers_gets_only_the_last_of_quick_changes_and_nothing_at_start() {
        let mut bench = Bench::new(board(), FakeHost::default());
        for effect in [Effect::Static, Effect::Off, Effect::Rainbow] {
            bench.change(effect);
            bench.pass(Duration::from_millis(200));
        }
        assert_eq!(bench.writes(), 0);
        bench.pass(MINUTE);
        assert_eq!(bench.status(), LightStatus::Applied);
        let log = bench.fake.log.take();
        let effects: Vec<_> = log.iter().filter(|r| r[1] == 0x10).map(|r| r[4]).collect();
        assert_eq!(effects, [0x0E]);

        let mut restarted = Bench::new(board(), bench.host);
        restarted.pass(MINUTE);
        assert_eq!(restarted.fake.opened.get(), 0);
    }

    #[test]
    fn another_program_keeps_its_lights_until_it_ends() {
        for target in [pad(), board()] {
            let host = FakeHost::default();
            host.rival.set(Some("OpenRGB"));
            let mut bench = Bench::new(target, host);
            bench.change(Effect::Static);
            bench.pass(MINUTE);
            assert_eq!(bench.status(), LightStatus::InUse("OpenRGB".into()));
            assert_eq!((bench.fake.opened.get(), bench.engine.next_due()), (0, None));
            bench.host.rival.set(None);
            bench.send(Command::Retry);
            assert_eq!(bench.status(), LightStatus::Applied);
        }
    }

    #[test]
    fn a_moving_effect_yields_to_a_program_that_starts_later() {
        let mut bench = Bench::new(pad(), FakeHost::default());
        bench.change(Effect::Rainbow);
        bench.pass(MINUTE);
        assert!(bench.host.looks.get() <= 3, "looking is not free");
        bench.host.rival.set(Some("SignalRGB"));
        bench.pass(MINUTE);
        assert_eq!(bench.status(), LightStatus::InUse("SignalRGB".into()));
    }

    #[test]
    fn a_controller_gets_its_light_back_when_it_returns() {
        let mut bench = Bench::new(pad(), FakeHost::default());
        bench.change(Effect::Battery);
        assert_eq!(bench.writes(), 1);
        bench.send(Command::Targets(vec![Target { battery: Some(20), ..pad() }]));
        assert_eq!(bench.writes(), 1, "the level changed");
        bench.send(Command::Targets(vec![Target { online: false, ..pad() }]));
        bench.pass(MINUTE);
        assert_eq!((bench.writes(), bench.status()), (0, LightStatus::Idle));
        bench.send(Command::Targets(vec![pad()]));
        assert_eq!((bench.writes(), bench.status()), (1, LightStatus::Applied));
    }

    #[test]
    fn failures_are_retried_slowly_but_never_on_a_board_that_remembers() {
        for (target, retried) in [(pad(), true), (board(), false)] {
            let mut bench = Bench::new(target, FakeHost::default());
            bench.fake.broken.set(true);
            bench.change(Effect::Static);
            bench.pass(Duration::from_secs(1));
            assert!(matches!(bench.status(), LightStatus::Failed(_)));
            bench.fake.broken.set(false);
            bench.pass(MINUTE);
            assert_eq!(bench.status() == LightStatus::Applied, retried);
        }
    }

    fn state(id: &str, kind: DeviceKind) -> DeviceState {
        DeviceState {
            id: id.into(),
            name: id.into(),
            kind,
            link: Link::Usb,
            status: Status::PluggedIn,
            level: None,
            coarse: false,
            alert: AlertRule::default(),
            lights: None,
            borrowed: None,
            power: Default::default(),
        }
    }

    #[test]
    fn the_shared_effect_follows_the_place_and_is_written_once_to_a_board_that_remembers() {
        let mut bench = Bench::new(pad(), FakeHost::default());
        let desk = &bench.host.desk;
        desk.borrow_mut().1 = vec![state("x", DeviceKind::Gamepad)];
        bench.host.share(Effect::Gradient);
        bench.send(Command::AllChanged);
        assert_eq!(bench.writes(), 1);
        bench.send(Command::Moved);
        assert_eq!(bench.writes(), 0, "alone, it is the whole desk anywhere");

        let mut wide = state("y", DeviceKind::Keyboard);
        wide.lights = bench.engine.lights().pop().map(|(_, lights)| lights);
        bench.host.desk.borrow_mut().1.push(wide);
        bench.send(Command::Moved);
        assert_eq!(bench.writes(), 1);
        let there = Place { x: 800, y: 0 };
        bench.host.desk.borrow_mut().0.places.insert("x".into(), there);
        bench.send(Command::Moved);
        assert_eq!(bench.writes(), 1);

        let mut bench = Bench::new(board(), FakeHost::default());
        bench.host.share(Effect::Sparkle);
        bench.send(Command::AllChanged);
        bench.pass(MINUTE);
        let effects = |bench: &Bench| {
            let log = bench.fake.log.take();
            log.iter().filter(|r| r[1] == 0x10).map(|r| r[4]).collect::<Vec<_>>()
        };
        assert_eq!(effects(&bench), [0x02], "it breathes instead");
        assert!(bench.host.choice.get().sent);
        bench.send(Command::Moved);
        bench.pass(MINUTE);
        assert!(effects(&bench).is_empty());
    }

    fn memory(remembers: bool) -> Target {
        let effects = Supported::software()
            .into_iter()
            .filter(|s| matches!(s.effect, Effect::Static | Effect::Rainbow))
            .collect();
        let part = Part {
            id: "inside:memory".into(),
            name: "Memory".into(),
            kind: DeviceKind::Memory,
            effects,
            zones: vec![Zone { name: "Module 1".into(), leds: 5 }],
            remembers,
            streams: false,
        };
        let info = HidInfo::default();
        Target { id: part.id.clone(), info, part: Some(part), online: true, battery: None }
    }

    #[test]
    fn a_part_gets_its_lights_again_unless_it_remembers_them() {
        for remembers in [false, true] {
            let (fake, host, mut engine) =
                (Fake::default(), FakeHost::default(), Engine::default());
            let start = Instant::now();
            engine.handle(Command::Targets(vec![memory(remembers)]), start, &host);
            engine.tick(&fake, start, &host);
            assert!(host.helper.borrow().0.is_empty(), "nothing was chosen");
            assert_eq!(engine.lights()[0].1.zones.len(), 1, "known without asking");

            host.choose(Effect::Rainbow);
            engine.handle(Command::Changed("inside:memory".into()), start, &host);
            engine.tick(&fake, start + QUIET, &host);
            assert_eq!(engine.lights()[0].1.status, LightStatus::Applied);
            assert_eq!(engine.next_due(), None, "it moves by itself");

            let later = start + Duration::from_secs(60);
            engine.handle(Command::Resumed, later, &host);
            engine.tick(&fake, later + WAKE, &host);
            // The computer was off.
            let mut engine = Engine::default();
            engine.handle(Command::Targets(vec![memory(remembers)]), later, &host);
            engine.tick(&fake, later, &host);
            assert_eq!(host.helper.borrow().0.len(), if remembers { 1 } else { 3 });
        }
    }

    #[test]
    fn a_part_that_fails_is_tried_again_only_when_asked() {
        let (fake, host, mut engine) = (Fake::default(), FakeHost::default(), Engine::default());
        let now = Instant::now();
        host.choose(Effect::Static);
        host.helper.borrow_mut().1 = true;
        engine.handle(Command::Targets(vec![memory(false)]), now, &host);
        engine.tick(&fake, now, &host);
        assert_eq!(engine.lights()[0].1.status, LightStatus::Failed("gone".into()));
        assert_eq!(engine.next_due(), None);
        host.helper.borrow_mut().1 = false;
        engine.handle(Command::Retry, now, &host);
        engine.tick(&fake, now, &host);
        assert_eq!(engine.lights()[0].1.status, LightStatus::Applied);
    }

    #[test]
    fn another_process_gets_frames_and_all_of_it_again_after_it_restarts() {
        let (fake, host, mut engine) = (Fake::default(), FakeHost::default(), Engine::default());
        let mut target = memory(false);
        target.id = "1234:abcd".into();
        let part = target.part.as_mut().unwrap();
        (part.id, part.streams) = ("usb:1234:abcd".into(), true);
        part.effects = Supported::software();
        let now = Instant::now();
        host.choose(Effect::Static);
        engine.handle(Command::Targets(vec![target.clone()]), now, &host);
        engine.tick(&fake, now, &host);
        assert_eq!(host.shown.borrow().len(), 1);
        assert_eq!(host.shown.borrow()[0].len(), 5, "one color for each LED");
        assert_eq!(engine.next_due(), None, "nothing moves");
        assert!(!engine.lights()[0].1.onboard);

        engine.handle(Command::Targets(vec![target.clone()]), now, &host);
        engine.tick(&fake, now, &host);
        assert_eq!(host.shown.borrow().len(), 1);
        target.info.path = "2".into();
        engine.handle(Command::Targets(vec![target]), now, &host);
        engine.tick(&fake, now, &host);
        assert_eq!(host.shown.borrow().len(), 2);

        host.choose(Effect::Rainbow);
        engine.handle(Command::Changed("1234:abcd".into()), now, &host);
        engine.tick(&fake, now, &host);
        engine.tick(&fake, now + FRAME, &host);
        assert_eq!(host.shown.borrow().len(), 4);
        assert!(host.helper.borrow().0.is_empty());
    }

    #[test]
    fn waits_for_the_other_program_before_it_asks_the_helper() {
        let (fake, host, mut engine) = (Fake::default(), FakeHost::default(), Engine::default());
        let now = Instant::now();
        host.choose(Effect::Static);
        host.rival.set(Some("OpenRGB"));
        engine.handle(Command::Targets(vec![memory(false)]), now, &host);
        engine.tick(&fake, now, &host);
        assert_eq!(engine.lights()[0].1.status, LightStatus::InUse("OpenRGB".into()));
        assert!(host.helper.borrow().0.is_empty());
    }
}
