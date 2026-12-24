//! Finds devices and keeps their battery levels current, on one thread that sleeps in between.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use hub_core::{
    AlertRule, Borrowed, BorrowedState, Bus, DeviceKind, DeviceState, FanMode, FanReport, FanRule,
    HelperState, HidInfo, Lighting, Lights, Link, Part, Path, Place, Rgb, Sample, Settings,
    Snapshot, Status, Unit, Update, say,
};
use hub_drivers::{Driver, Found, catalog, driver_for, fallback, has_own_lights, light_driver_for};
use hub_transport::{HidApiTransport, HidDevice, HidTransport};

use crate::borrowed::{self, Ask, Outcome, Present, Product};
use crate::lights::{Choice, Command, Engine, Host, Target};
use crate::{fans, inside, programs, shell, store::Store};

/// Waits after a device appears or stops answering: links take a few seconds to come up.
const SETTLE: [u64; 4] = [3, 5, 10, 15];
/// Misses before a silent device is reported.
const PATIENCE: usize = 3;
/// Windows announces devices; elsewhere only a rescan finds them. It also notices devices that
/// another program released.
const RESCAN: Duration = Duration::from_secs(if cfg!(windows) { 300 } else { 30 });
/// How often to see whether a program that uses the lights inside the computer was closed.
const AGAIN: Duration = Duration::from_secs(60);
/// One physical device arrives as several collections.
const DEBOUNCE: Duration = Duration::from_secs(1);
/// For so long after a cable was connected, the receiver may still speak for the device.
const PLUGGING: u64 = 60;
/// How soon a receiver is asked again in that time.
const PLUGGING_WAIT: Duration = Duration::from_secs(5);
/// A device moved to its cable if it was read wirelessly up to this many seconds before.
const MOVED: u64 = 900;

enum Event {
    DevicesChanged,
    Refresh,
    /// What the helper found inside the computer.
    Parts(HelperState, Vec<Part>),
    /// What became of the products for the controllers of OpenRGB.
    Borrowed,
}

struct State {
    revision: u64,
    snapshot: Snapshot,
    /// By device id, one list for each thread.
    lights: [Vec<(String, Lights)>; 3],
    /// Of the products for the controllers of OpenRGB.
    borrowed: Outcome,
    store: Store,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub struct Monitor {
    shared: Shared,
    events: Mutex<Sender<Event>>,
    /// One for each thread, see `INSIDE`.
    lights: [Mutex<Sender<Command>>; 3],
    parts: Mutex<Sender<()>>,
    borrowed: Mutex<Sender<Ask>>,
    fans: Mutex<Sender<fans::Command>>,
}

impl Monitor {
    pub fn start() -> Result<Self> {
        let store = Store::open(unix_now());
        let mut poller = Poller::known(store.devices(), store.places().clone(), fallback());
        let snapshot =
            Snapshot { scanning: true, settings: store.settings(), ..Default::default() };
        let state = State {
            revision: 1,
            snapshot,
            lights: Default::default(),
            borrowed: Default::default(),
            store,
        };
        let shared = Shared::new((Mutex::new(state), Condvar::new()));
        // The helper takes seconds to start. On its own thread no other light waits for it.
        let (inside_lights, commands) = mpsc::channel();
        let owner = shared.clone();
        thread::Builder::new()
            .name("lights inside".into())
            .spawn(move || run_lights(&owner, &commands, &NoHid, INSIDE))?;
        let (lights, commands) = mpsc::channel();
        let owner = shared.clone();
        thread::Builder::new().name("lights".into()).spawn(move || {
            // Its own, because it must stay on this thread.
            match HidApiTransport::new() {
                Ok(transport) => run_lights(&owner, &commands, &transport, OUTSIDE),
                Err(error) => eprintln!("lights: {error:#}"),
            }
        })?;
        // One that takes long to answer keeps no other device waiting.
        let (usb_lights, commands) = mpsc::channel();
        let owner = shared.clone();
        thread::Builder::new()
            .name("usb lights".into())
            .spawn(move || run_lights(&owner, &commands, &NoHid, BORROWED))?;
        let usb_targets = usb_lights.clone();
        let targets = [inside_lights.clone(), lights.clone(), usb_lights.clone()];
        let (events, inbox) = mpsc::channel();
        let (ask, asks) = mpsc::channel();
        let (found, own) = (events.clone(), ask.clone());
        let _ = ask.send(Ask::Allow(shared.0.lock().unwrap().store.borrowed().clone()));
        let owner = shared.clone();
        thread::Builder::new().name("usb lights process".into()).spawn(move || {
            borrowed::run(&asks, &own, &|outcome| {
                if outcome.parts.is_empty() {
                    // Without waiting for the batteries that are being read.
                    let _ = usb_targets.send(Command::Targets(Vec::new()));
                }
                let (state, changed) = &*owner;
                let state = &mut *state.lock().unwrap();
                state.borrowed = outcome;
                attach_borrowed(&state.borrowed, &mut state.snapshot.devices);
                state.revision += 1;
                changed.notify_all();
                let _ = found.send(Event::Borrowed);
            });
        })?;
        let borrowed = ask.clone();
        let (parts, look) = mpsc::channel();
        let found = events.clone();
        thread::Builder::new().name("inside".into()).spawn(move || {
            loop {
                let waits = Cell::new(false);
                let report = |state, parts| {
                    waits.set(matches!(state, HelperState::InUse(_)));
                    let _ = found.send(Event::Parts(state, parts));
                };
                inside::look(&report);
                // Until the other program was closed, or until someone asks.
                let asked = match waits.get() {
                    true => look.recv_timeout(AGAIN),
                    false => look.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                if asked == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
                // Several requests are one.
                while look.try_recv().is_ok() {}
            }
        })?;
        let (fans, commands) = mpsc::channel();
        let owner = shared.clone();
        thread::Builder::new().name("fans".into()).spawn(move || {
            fans::run(&commands, || owner.0.lock().unwrap().store.fans());
        })?;
        let sender = Mutex::new(events.clone());
        let watching = hub_transport::watch_changes(move || {
            let _ = sender.lock().unwrap().send(Event::DevicesChanged);
        });
        if let Err(error) = watching {
            eprintln!("{error:#}"); // the periodic rescan still works
        }
        let output = shared.clone();
        thread::Builder::new().name("monitor".into()).spawn(move || {
            let mut transport: Option<HidApiTransport> = None;
            loop {
                let publish = |poller: &Poller| {
                    output.0.lock().unwrap().store.set_places(&poller.places);
                    let _ = ask.send(Ask::Present(poller.borrowable()));
                    let snapshot = poller.snapshot();
                    let targets_now =
                        poller.light_targets(&snapshot, &output.0.lock().unwrap().borrowed);
                    // First, because the lights look their devices up in it.
                    publish(&output, snapshot);
                    let mut lists: [Vec<Target>; 3] = Default::default();
                    for target in targets_now {
                        let thread = match &target.part {
                            None => OUTSIDE,
                            Some(part) if borrowed::is_borrowed(part) => BORROWED,
                            Some(_) => INSIDE,
                        };
                        lists[thread].push(target);
                    }
                    for (thread, list) in targets.iter().zip(lists) {
                        let _ = thread.send(Command::Targets(list));
                    }
                };
                // Created here because it must stay on this thread; retried on every scan.
                let scanned = match &mut transport {
                    Some(t) => poller.scan(t),
                    None => HidApiTransport::new().and_then(|t| poller.scan(transport.insert(t))),
                };
                poller.error = scanned.err().map(|e| format!("{e:#}"));
                let rescan_at = Instant::now() + RESCAN;
                loop {
                    if let Some(t) = &transport {
                        while poller.poll_next(t, Instant::now(), &publish) {}
                    }
                    publish(&poller);
                    let next = poller.next_due().map_or(rescan_at, |due| due.min(rescan_at));
                    match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                        Ok(event @ (Event::Parts(..) | Event::Borrowed)) => poller.take(event),
                        Ok(first) => {
                            let mut refresh = matches!(first, Event::Refresh);
                            while !refresh {
                                match inbox.recv_timeout(DEBOUNCE) {
                                    Ok(event) => {
                                        refresh = matches!(event, Event::Refresh);
                                        poller.take(event);
                                    }
                                    Err(_) => break,
                                }
                            }
                            while let Ok(event) = inbox.try_recv() {
                                poller.take(event);
                            }
                            poller.restart();
                            break;
                        }
                        Err(RecvTimeoutError::Timeout) if Instant::now() >= rescan_at => break,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        })?;
        Ok(Self {
            shared,
            events: Mutex::new(events),
            lights: [inside_lights, lights, usb_lights].map(Mutex::new),
            parts: Mutex::new(parts),
            borrowed: Mutex::new(borrowed),
            fans: Mutex::new(fans),
        })
    }

    pub fn refresh(&self) {
        let _ = self.events.lock().unwrap().send(Event::Refresh);
        let _ = self.parts.lock().unwrap().send(());
        let _ = self.borrowed.lock().unwrap().send(Ask::Retry);
        self.command(Command::Retry);
    }

    /// The computer is back from sleep.
    pub fn resumed(&self) {
        self.command(Command::Resumed);
        let _ = self.fans.lock().unwrap().send(fans::Command::Changed);
    }

    /// Asks the hardware, so it can take a while.
    pub fn fans(&self) -> (HelperState, FanReport, Vec<FanRule>) {
        let (helper, report) = fans::look();
        (helper, report, self.shared.0.lock().unwrap().store.fans())
    }

    /// The helper adds the temperatures that only an administrator can read.
    #[cfg(windows)]
    pub fn computer(&self) -> Vec<Unit> {
        let mut units = crate::computer::units();
        let sensors = fans::look().1.sensors;
        let sensor = |id| sensors.iter().find(|s| s.id == id);
        if let Some((unit, cpu)) = units.first_mut().zip(sensor("cpu")) {
            (unit.celsius, unit.limit) = (cpu.celsius, cpu.limit);
        }
        units.extend(sensor("board").map(|board| Unit {
            celsius: board.celsius,
            ..Unit::new(hub_core::UnitKind::Motherboard, hub_core::local_name(&board.name))
        }));
        units
    }

    #[cfg(not(windows))]
    pub fn computer(&self) -> Vec<Unit> {
        Vec::new()
    }

    pub fn set_fan(&self, id: String, mode: FanMode) -> Result<(), String> {
        mode.check()?;
        self.shared.0.lock().unwrap().store.set_fan(id, mode);
        let _ = self.fans.lock().unwrap().send(fans::Command::Changed);
        Ok(())
    }

    /// At the end of the agent. The helper would notice too, but later.
    pub fn release_fans(&self) {
        let (done, released) = mpsc::channel();
        let _ = self.fans.lock().unwrap().send(fans::Command::Quit(done));
        let _ = released.recv_timeout(Duration::from_secs(3));
    }

    fn command(&self, command: Command) {
        for lights in &self.lights {
            let _ = lights.lock().unwrap().send(command.clone());
        }
    }

    pub fn set_lighting(&self, id: String, lighting: Option<Lighting>) -> Result<(), String> {
        let store = &mut self.shared.0.lock().unwrap().store;
        if store.desk().shared.is_some() {
            return Err(say!(
                "One effect for all devices is on. Turn it off first.",
                "Um efeito para todos os dispositivos está ligado. Desligue-o primeiro.",
                "Hay un efecto activo para todos los dispositivos. Desactívalo primero.",
                "Ein Effekt für alle Geräte ist aktiv. Schalten Sie ihn zuerst aus."
            )
            .into());
        }
        store.set_lighting(id.clone(), lighting);
        self.command(Command::Changed(id));
        Ok(())
    }

    pub fn set_shared(&self, lighting: Option<Lighting>) {
        self.change_desk(|store| store.set_shared(lighting));
        self.command(Command::AllChanged);
    }

    pub fn set_place(&self, id: String, place: Place) {
        self.change_desk(|store| store.set_place(id, place));
        self.command(Command::Moved);
    }

    pub fn save_profile(&self, name: &str) -> Result<(), String> {
        self.change_desk(|store| store.save_profile(name))
    }

    pub fn apply_profile(&self, name: &str) -> Result<(), String> {
        self.change_desk(|store| store.apply_profile(name))?;
        self.command(Command::AllChanged);
        Ok(())
    }

    pub fn delete_profile(&self, name: &str) {
        self.change_desk(|store| store.delete_profile(name));
    }

    fn change_desk<T>(&self, change: impl FnOnce(&mut Store) -> T) -> T {
        let (state, changed) = &*self.shared;
        let state = &mut *state.lock().unwrap();
        let result = change(&mut state.store);
        state.snapshot.desk = state.store.desk().clone();
        state.revision += 1;
        changed.notify_all();
        result
    }

    pub fn set_settings(&self, settings: Settings) {
        let (state, changed) = &*self.shared;
        let state = &mut *state.lock().unwrap();
        state.store.set_settings(settings);
        state.snapshot.settings = settings;
        state.revision += 1;
        changed.notify_all();
    }

    /// Whether the controllers of OpenRGB may control these products.
    pub fn set_borrowed(&self, products: Vec<String>, on: bool) {
        let store = &mut self.shared.0.lock().unwrap().store;
        store.set_borrowed(products, on);
        let _ = self.borrowed.lock().unwrap().send(Ask::Allow(store.borrowed().clone()));
    }

    pub fn settings(&self) -> Settings {
        self.shared.0.lock().unwrap().store.settings()
    }

    pub fn set_update(&self, update: Update) {
        let (state, changed) = &*self.shared;
        let state = &mut *state.lock().unwrap();
        state.snapshot.update = update;
        state.revision += 1;
        changed.notify_all();
    }

    /// Nobody sees the lights of a locked computer.
    pub fn set_locked(&self, locked: bool) {
        self.command(Command::Locked(locked));
    }

    /// Waits while the revision is still `after`, up to `timeout`.
    pub fn snapshot(&self, after: Option<u64>, timeout: Duration) -> (u64, Snapshot) {
        let (state, changed) = &*self.shared;
        let state = state.lock().unwrap();
        let state =
            changed.wait_timeout_while(state, timeout, |s| Some(s.revision) == after).unwrap().0;
        (state.revision, state.snapshot.clone())
    }

    pub fn history(&self, id: &str) -> Vec<Sample> {
        self.shared.0.lock().unwrap().store.history(id)
    }

    pub fn set_alert(&self, id: String, rule: AlertRule) {
        let (state, changed) = &*self.shared;
        let state = &mut *state.lock().unwrap();
        state.store.set_alert(id, rule, &mut state.snapshot.devices);
        state.revision += 1;
        changed.notify_all();
    }
}

fn publish(shared: &Shared, mut snapshot: Snapshot) {
    let (state, changed) = &**shared;
    let alerts = {
        let mut state = state.lock().unwrap();
        let alerts = state.store.record(&mut snapshot.devices, unix_now());
        attach(&state.lights, &mut snapshot.devices);
        attach_borrowed(&state.borrowed, &mut snapshot.devices);
        snapshot.desk = state.store.desk().clone();
        snapshot.settings = state.store.settings();
        snapshot.update = state.snapshot.update.clone();
        if state.snapshot != snapshot {
            state.snapshot = snapshot;
            state.revision += 1;
            changed.notify_all();
        }
        alerts
    };
    for alert in alerts {
        shell::notify(&alert.title, &alert.text, true);
    }
}

fn attach(lights: &[Vec<(String, Lights)>], devices: &mut [DeviceState]) {
    for device in devices {
        device.lights =
            lights.iter().flatten().find(|(id, _)| *id == device.id).map(|(_, l)| l.clone());
    }
}

fn attach_borrowed(outcome: &Outcome, devices: &mut [DeviceState]) {
    for borrowed in devices.iter_mut().filter_map(|d| d.borrowed.as_mut()) {
        borrowed.state = outcome.state(&borrowed.products);
    }
}

impl Host for Shared {
    fn choice(&self, id: &str) -> Choice {
        self.0.lock().unwrap().store.lighting(id)
    }
    fn mark_sent(&self, id: &str, lighting: Lighting) {
        self.0.lock().unwrap().store.lighting_sent(id, lighting);
    }
    fn rival(&self, rivals: &[(&str, &str)]) -> Option<String> {
        programs::rival(rivals)
    }
    fn path(&self, id: &str) -> Option<Path> {
        let state = self.0.lock().unwrap();
        state.store.desk().path(id, &state.snapshot.devices)
    }
    fn light_part(&self, id: &str, lighting: &Lighting) -> Result<()> {
        match id.starts_with("usb:") {
            true => borrowed::apply(id, lighting),
            false => inside::apply(id, lighting),
        }
    }
    fn show_part(&self, id: &str, colors: &[Rgb]) -> Result<()> {
        borrowed::show(id, colors)
    }
}

/// Indices of `State::lights` and `Monitor::lights`.
const INSIDE: usize = 0;
const OUTSIDE: usize = 1;
const BORROWED: usize = 2;

/// For what another process reaches.
struct NoHid;

impl HidTransport for NoHid {
    fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
        Ok(Vec::new())
    }
    fn open(&self, _: &HidInfo) -> Result<Box<dyn HidDevice>> {
        anyhow::bail!("this is not a HID device")
    }
}

fn run_lights(
    shared: &Shared,
    commands: &Receiver<Command>,
    transport: &dyn HidTransport,
    kind: usize,
) {
    let mut engine = Engine::default();
    let mut known = Vec::new();
    loop {
        let command = match engine.next_due() {
            None => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(due) => commands.recv_timeout(due.saturating_duration_since(Instant::now())),
        };
        match command {
            Ok(command) => engine.handle(command, Instant::now(), shared),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        engine.tick(transport, Instant::now(), shared);
        let lights = engine.lights();
        if lights == known {
            continue;
        }
        let same_devices = lights.iter().map(|(id, _)| id).eq(known.iter().map(|(id, _)| id));
        known.clone_from(&lights);
        {
            let (state, changed) = &**shared;
            let state = &mut *state.lock().unwrap();
            state.lights[kind] = lights;
            attach(&state.lights, &mut state.snapshot.devices);
            state.revision += 1;
            changed.notify_all();
        }
        if !same_devices {
            // The shared effect now has a longer or shorter way.
            engine.handle(Command::Moved, Instant::now(), shared);
        }
    }
}

/// A HID collection with a driver, and the devices found behind it.
struct Source {
    info: HidInfo,
    driver: &'static dyn Driver,
    /// Stable part of the ids of its devices.
    key: String,
    due: Instant,
    /// Polls in a row without a level.
    misses: usize,
    /// Read at least once since it appeared or since the last refresh.
    polled: bool,
    /// By the driver's name for the place where each one is connected.
    devices: Vec<(String, DeviceState)>,
}

/// Which device was last connected in each place of a receiver, where the device itself has
/// another id. A receiver cannot tell while the device is away, for example on its cable.
///
/// Also has products that turned out to be the cable of a device, by their own id. One that has
/// itself as the value is certainly another device.
pub type Places = BTreeMap<String, String>;

#[derive(Default)]
struct Poller {
    /// Every collection of the last scan.
    present: Vec<HidInfo>,
    /// When each product was connected, in Unix time. 0 for those of the first scan.
    appeared: BTreeMap<String, u64>,
    scanned: bool,
    sources: Vec<Source>,
    /// Unplugged devices with a last known level.
    gone: Vec<DeviceState>,
    /// Present devices without a battery driver.
    others: Vec<DeviceState>,
    places: Places,
    /// Finds more devices on its own. Always the last source, if there is one.
    fallback: Option<&'static dyn Driver>,
    /// Inside the computer.
    parts: Vec<Part>,
    helper: HelperState,
    error: Option<String>,
}

impl Poller {
    fn known(
        gone: Vec<DeviceState>,
        places: Places,
        fallback: Option<&'static dyn Driver>,
    ) -> Self {
        Self { gone, places, fallback, ..Default::default() }
    }

    fn scan(&mut self, transport: &mut dyn HidTransport) -> Result<()> {
        let mut infos = transport.enumerate()?;
        let blocked = transport.blocked(&infos);
        infos.sort_by(|a, b| a.path.cmp(&b.path));

        let mut old = std::mem::take(&mut self.sources);
        let mut driven = HashSet::new();
        for info in &infos {
            let Some(driver) = driver_for(info, &infos) else { continue };
            driven.insert((info.vid, info.pid));
            if let Some(at) = old.iter().position(|s| s.info.path == info.path) {
                self.sources.push(old.swap_remove(at));
                continue;
            }
            self.sources.push(Source {
                info: info.clone(),
                driver,
                key: String::new(),
                due: Instant::now(),
                misses: 0,
                polled: false,
                devices: Vec::new(),
            });
        }
        if let Some(driver) = self.fallback {
            let known = old.iter().position(|s| s.is_fallback());
            self.sources.push(match known {
                Some(at) => old.swap_remove(at),
                None => Source {
                    info: HidInfo::default(),
                    driver,
                    key: FALLBACK.into(),
                    due: Instant::now(),
                    misses: 0,
                    polled: false,
                    devices: Vec::new(),
                },
            });
        }
        // Keys number identical units, skipping the numbers that known sources already have.
        let mut keys: HashSet<String> = self.sources.iter().map(|s| s.key.clone()).collect();
        for source in self.sources.iter_mut().filter(|s| s.key.is_empty()) {
            let base = format!("{:04x}:{:04x}", source.info.vid, source.info.pid);
            source.key = (1..)
                .map(|n| if n == 1 { base.clone() } else { format!("{base}#{n}") })
                .find(|key| !keys.contains(key))
                .unwrap();
            keys.insert(source.key.clone());
            // Its devices may be known from before.
            let prefix = format!("{}:", source.key);
            let places = &self.places;
            let slot = |device: &DeviceState| {
                let place =
                    places.iter().find(|(p, id)| p.starts_with(&prefix) && **id == device.id);
                let place = place.map_or(&device.id, |(place, _)| place);
                place.strip_prefix(&prefix).map(String::from)
            };
            let known = self.gone.extract_if(.., |d| slot(d).is_some());
            source.devices = known.map(|d| (slot(&d).unwrap(), d)).collect();
            for (_, device) in &mut source.devices {
                device.status = Status::Checking;
            }
        }
        for (_, device) in old.into_iter().flat_map(|s| s.devices) {
            retire(&mut self.gone, device);
        }

        let mut groups: BTreeMap<(u16, u16), Vec<&HidInfo>> = BTreeMap::new();
        for info in infos.iter().filter(|i| !driven.contains(&(i.vid, i.pid))) {
            groups.entry((info.vid, info.pid)).or_default().push(info);
        }
        let present = groups.iter().map(|(&ids, infos)| describe(ids, infos, false));
        let locked = blocked
            .iter()
            .filter(|ids| !driven.contains(ids) && !groups.contains_key(ids))
            .map(|&ids| describe(ids, &[], true));
        self.others = present.chain(locked).collect();
        let now = if self.scanned { unix_now() } else { 0 };
        let before = std::mem::take(&mut self.appeared);
        let ids = infos.iter().map(product_id);
        self.appeared = ids.map(|id| (id.clone(), *before.get(&id).unwrap_or(&now))).collect();
        self.scanned = true;
        self.present = infos;
        Ok(())
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Parts(state, parts) => (self.helper, self.parts) = (state, parts),
            Event::Borrowed | Event::DevicesChanged | Event::Refresh => {}
        }
    }

    /// Connected products that only the controllers of OpenRGB can light.
    fn borrowable(&self) -> Present {
        let product = |i: &HidInfo| (i.vid, i.pid);
        let own: HashSet<Product> =
            self.present.iter().filter(|i| has_own_lights(i)).map(product).collect();
        let known = self.present.iter().filter(|i| borrowed::name(i).is_some());
        let known: HashSet<Product> = known.map(product).filter(|p| !own.contains(p)).collect();
        let mut present = Present::new();
        for info in self.present.iter().filter(|i| known.contains(&product(i))) {
            present.entry(product(info)).or_default().push(info.path.clone());
        }
        present
    }

    /// The listed device that this product belongs to.
    fn owner<'a>(&self, devices: &'a [DeviceState], product: Product) -> Option<&'a DeviceState> {
        let source = self.sources.iter().find(|s| (s.info.vid, s.info.pid) == product);
        let own = source.and_then(|s| s.devices.first()).map(|(_, device)| device.id.clone());
        let id = own.unwrap_or_else(|| format!("{:04x}:{:04x}", product.0, product.1));
        let id = self.joined(&id).map_or(id, |device| device.id.clone());
        devices.iter().find(|d| d.id == id || is_behind(&d.id, &id))
    }

    /// Reads everything again soon, with the short waits.
    fn restart(&mut self) {
        for source in &mut self.sources {
            source.due = Instant::now();
            source.misses = 0;
            source.polled = false;
        }
    }

    fn next_due(&self) -> Option<Instant> {
        self.sources.iter().map(|s| s.due).min()
    }

    /// Polls one source that is due. Returns false when there is none.
    fn poll_next(
        &mut self,
        transport: &dyn HidTransport,
        now: Instant,
        publish: &dyn Fn(&Self),
    ) -> bool {
        let Some(at) = (0..self.sources.len())
            .filter(|&i| self.sources[i].due <= now)
            .min_by_key(|&i| self.sources[i].due)
        else {
            return false;
        };
        publish(self);
        let source = &mut self.sources[at];
        let result = source.driver.poll(transport, &source.info, &self.present);
        source.apply(result, &mut self.gone, &mut self.places, unix_now());
        source.polled = true;
        source.due = Instant::now() + source.wait();
        self.ask_receivers_again(unix_now());
        self.learn_cables();
        true
    }

    /// A receiver that still had the device as its cable was connected would be asked minutes later,
    /// and until then the device would look wireless.
    fn ask_receivers_again(&mut self, now: u64) {
        let new = |s: &&Source| {
            self.appeared.get(&product_id(&s.info)).is_some_and(|at| at + PLUGGING > now)
        };
        let devices = self.sources.iter().filter(new).flat_map(|s| &s.devices);
        let plugged = devices.filter(|(_, d)| d.status == Status::PluggedIn);
        let plugged: HashSet<String> = plugged.map(|(_, d)| d.id.clone()).collect();
        let soon = Instant::now() + PLUGGING_WAIT;
        for source in &mut self.sources {
            let mut devices = source.devices.iter();
            if devices.any(|(_, d)| d.status == Status::Active && plugged.contains(&d.id)) {
                source.due = source.due.min(soon);
            }
        }
    }

    /// Recognizes products that are the cable of a wireless device, when neither of the two says
    /// so: the device fell silent as a product of the same maker and kind appeared.
    fn learn_cables(&mut self) {
        let mut learned = Vec::new();
        for cable in self.cables() {
            let product = cable.id.get(..9).unwrap_or(&cable.id);
            let appeared = self.appeared.get(product).copied().unwrap_or(0);
            let wireless = |(source, device): &(&Source, &DeviceState)| {
                let vendor = if source.is_fallback() { &device.id } else { &source.key };
                matches!(device.link, Link::Receiver | Link::Bluetooth)
                    && device.kind == cable.kind
                    && vendor.get(..5) == cable.id.get(..5)
            };
            let all = self.sources.iter().flat_map(|s| s.devices.iter().map(move |(_, d)| (s, d)));
            let mut all = all.filter(wireless);
            let known = self.places.get(&cable.id);
            if let Some(known) = known {
                let read_at = |d: &DeviceState| d.level.map_or(0, |l| l.read_at);
                // Still in use without the cable, so that is another device.
                if *known != cable.id
                    && all.any(|(_, d)| {
                        d.id == *known
                            && d.status == Status::Active
                            && read_at(d) > appeared.max(1) + 60
                    })
                {
                    learned.push((cable.id.clone(), cable.id.clone()));
                }
                continue;
            }
            let (Some((_, device)), None) = (all.next(), all.next()) else { continue };
            let silent = !matches!(device.status, Status::Active | Status::Checking);
            let recent = device.level.is_some_and(|l| l.read_at + MOVED >= appeared);
            if appeared != 0 && silent && recent {
                learned.push((cable.id.clone(), device.id.clone()));
            }
        }
        self.places.extend(learned);
    }

    /// Devices on USB that may be a wireless one on its cable.
    fn cables(&self) -> impl Iterator<Item = &DeviceState> {
        let receiver = |name: &str| {
            let name = name.to_lowercase();
            ["receiver", "wireless", "2.4g", "dongle"].iter().any(|word| name.contains(word))
        };
        let borrowed = self.sources.iter().filter(|s| s.is_fallback()).flat_map(|s| &s.devices);
        let bare = self.others.iter().filter(move |d| !receiver(&d.name));
        bare.chain(borrowed.map(|(_, d)| d)).filter(|d| {
            d.link == Link::Usb
                && matches!(d.kind, DeviceKind::Mouse | DeviceKind::Keyboard | DeviceKind::Headset)
        })
    }

    /// The device that this one is the cable of.
    fn joined(&self, id: &str) -> Option<&DeviceState> {
        let known = self.places.get(id).filter(|known| *known != id)?;
        let connected = self.sources.iter().flat_map(|s| s.devices.iter().map(|(_, d)| d));
        connected.chain(&self.gone).find(|d| d.id == *known)
    }

    fn snapshot(&self) -> Snapshot {
        // Routine reads do not count, or clients would wake up for each of them.
        let scanning = self.sources.iter().any(|s| !s.polled);
        let mut devices: Vec<DeviceState> = Vec::new();
        let connected = self.sources.iter().flat_map(|s| s.devices.iter().map(|(_, d)| d));
        for device in connected.chain(&self.gone).chain(&self.others) {
            let mut device = DeviceState { borrowed: None, ..device.clone() };
            let joined = self.joined(&device.id);
            if let Some(target) = joined {
                device.id.clone_from(&target.id);
                device.name.clone_from(&target.name);
                if matches!(device.status, Status::Unavailable | Status::Asleep) {
                    device.status = Status::PluggedIn;
                }
            }
            match devices.iter_mut().find(|d| d.id == device.id) {
                Some(known) => merge(known, &device),
                None => devices.push(device),
            }
        }
        let mut unread = Vec::new();
        self.list_unread(&mut unread);
        for device in unread {
            if !devices.iter().any(|d| d.id == device.id) {
                devices.push(device);
            }
        }
        // A product is not listed besides the devices that were found behind it.
        let ids: Vec<_> = devices.iter().map(|d| d.id.clone()).collect();
        devices.retain(|d| !ids.iter().any(|id| is_behind(id, &d.id)));
        // Without a battery or lights there is nothing to do with it here.
        let borrowable = self.borrowable();
        let has_lights = |i: &&HidInfo| {
            light_driver_for(i).is_some() || borrowable.contains_key(&(i.vid, i.pid))
        };
        let lit: HashSet<_> = self.present.iter().filter(has_lights).map(product_id).collect();
        let useful = |d: &mut DeviceState| {
            let bare = d.id.len() == 9 && d.level.is_none() && !lit.contains(&d.id);
            let read = self.sources.iter().any(|s| s.devices.iter().any(|(_, own)| own.id == d.id));
            let trying = d.link == Link::Bluetooth
                && matches!(d.status, Status::Checking | Status::NoReading);
            !bare || read || trying
        };
        let mut unknown = devices.clone();
        devices.retain_mut(useful);
        let listed = |id: &str| devices.iter().any(|known| known.id == id);
        // The empty receiver of a listed device, which is on its cable, is no news either.
        let places = self.places.iter();
        unknown.retain(|d| {
            !listed(&d.id) && !places.clone().any(|(p, id)| is_behind(p, &d.id) && listed(id))
        });
        for &product in borrowable.keys() {
            let Some(id) = self.owner(&devices, product).map(|d| d.id.clone()) else { continue };
            let Some(device) = devices.iter_mut().find(|d| d.id == id) else { continue };
            let none = || Borrowed { products: Vec::new(), state: BorrowedState::Off };
            let known = device.borrowed.get_or_insert_with(none);
            known.products.push(borrowed::text(product));
        }
        devices.extend(self.parts.iter().map(describe_part));
        Snapshot {
            devices,
            unknown,
            scanning,
            error: self.error.clone(),
            helper: self.helper.clone(),
            ..Default::default()
        }
    }

    fn light_targets(&self, snapshot: &Snapshot, borrowed: &Outcome) -> Vec<Target> {
        let mut targets: Vec<(u8, Target)> = Vec::new();
        for info in self.present.iter().filter(|i| light_driver_for(i).is_some()) {
            let source = self.sources.iter().find(|s| s.info.path == info.path);
            let own = source.and_then(|s| s.devices.first()).map(|(_, device)| device);
            let id = own.map_or_else(|| product_id(info), |device| device.id.clone());
            let id = self.joined(&id).map_or(id, |device| device.id.clone());
            let mut listed = snapshot.devices.iter();
            let Some(device) = listed.find(|d| d.id == id || is_behind(&d.id, &id)) else {
                continue;
            };
            // Of a cable and a receiver, the one that reaches the device now.
            let rank = own.map_or(1, |device| match device.status {
                Status::PluggedIn => 2,
                Status::Active | Status::Unavailable => 1,
                _ => 0,
            });
            let known = targets.iter().position(|(_, t)| t.id == device.id);
            if known.is_some_and(|at| targets[at].0 >= rank) {
                continue;
            }
            let reached = [Status::Active, Status::Unavailable, Status::PluggedIn];
            let target = Target {
                id: device.id.clone(),
                info: info.clone(),
                part: None,
                online: reached.contains(&device.status),
                battery: device.level.map(|l| l.percent),
            };
            match known {
                Some(at) => targets[at] = (rank, target),
                None => targets.push((rank, target)),
            }
        }
        for part in &borrowed.parts {
            let own = |&&(vid, pid): &&Product| hub_ipc::usb::part_id(vid, pid) == part.id;
            let Some(&product) = borrowed.states.keys().find(own) else { continue };
            let Some(device) = self.owner(&snapshot.devices, product) else { continue };
            if targets.iter().any(|(_, t)| t.id == device.id) {
                continue; // reached by another way
            }
            let target = Target {
                id: device.id.clone(),
                info: HidInfo { path: borrowed.run.to_string(), ..Default::default() },
                part: Some(part.clone()),
                online: true,
                battery: device.level.map(|l| l.percent),
            };
            targets.push((0, target));
        }
        let parts = self.parts.iter().map(|part| Target {
            id: part.id.clone(),
            info: HidInfo::default(),
            part: Some(part.clone()),
            online: true,
            battery: None,
        });
        targets.into_iter().map(|(_, target)| target).chain(parts).collect()
    }

    /// Adds products that have a driver, but where it found no battery: a mouse that only works
    /// on its cable, or a receiver with nothing connected.
    fn list_unread(&self, devices: &mut Vec<DeviceState>) {
        let mut listed = HashSet::new();
        for source in self.sources.iter().filter(|s| !s.is_fallback()) {
            let ids = (source.info.vid, source.info.pid);
            let mut same = self.sources.iter().filter(|s| (s.info.vid, s.info.pid) == ids);
            // The device of an empty receiver may first have to be found on its cable.
            let settled = source.misses > 1 || source.info.bus == Bus::Bluetooth;
            let empty = same.all(|s| s.polled && s.devices.is_empty());
            if !settled || !empty || !listed.insert(ids) {
                continue;
            }
            let of_product = |i: &&HidInfo| (i.vid, i.pid) == ids;
            let infos: Vec<_> = self.present.iter().filter(of_product).collect();
            let mut device = describe(ids, &infos, false);
            device.status = match device.link {
                Link::Bluetooth if source.misses < PATIENCE => Status::Checking,
                Link::Bluetooth => Status::NoReading,
                _ => Status::PluggedIn,
            };
            devices.push(device);
        }
    }
}

/// Keeps a device that is no longer connected, if there is a level to remember.
fn retire(gone: &mut Vec<DeviceState>, mut device: DeviceState) {
    if device.level.is_none() {
        return;
    }
    device.status = Status::Disconnected;
    match gone.iter_mut().find(|d| d.id == device.id) {
        Some(known) => merge(known, &device),
        None => gone.push(device),
    }
}

/// Joins two views of one device, such as its cable and its receiver.
fn merge(known: &mut DeviceState, other: &DeviceState) {
    let read_at = |d: &DeviceState| d.level.map(|l| l.read_at);
    let level = if read_at(other) > read_at(known) { other.level } else { known.level };
    let rank = |d: &DeviceState| match d.status {
        Status::Active => 2,
        Status::PluggedIn => 1,
        _ => 0,
    };
    if rank(other) > rank(known) {
        *known = other.clone();
    }
    known.level = level;
}

fn product_id(info: &HidInfo) -> String {
    format!("{:04x}:{:04x}", info.vid, info.pid)
}

/// Whether the first id is that of a device found behind the product with the second one.
fn is_behind(id: &str, product: &str) -> bool {
    id.strip_prefix(product).is_some_and(|rest| rest.starts_with(':'))
}

const FALLBACK: &str = "wdbm";

impl Source {
    fn is_fallback(&self) -> bool {
        self.key == FALLBACK
    }

    fn apply(
        &mut self,
        result: Result<Vec<Found>>,
        gone: &mut Vec<DeviceState>,
        places: &mut Places,
        now: u64,
    ) {
        let failed = result.is_err();
        let found = result.unwrap_or_else(|error| {
            eprintln!("{}: {error:#}", self.key);
            Vec::new()
        });
        let mut before = std::mem::take(&mut self.devices);
        for item in found {
            let at = before.iter().position(|(slot, _)| *slot == item.slot);
            let mut known = at.map(|at| before.remove(at).1);
            let place = format!("{}:{}", self.key, item.slot);
            let id = match (item.unit, &known) {
                (Some(unit), _) => {
                    places.insert(place.clone(), unit.clone());
                    unit
                }
                (None, Some(known)) => known.id.clone(),
                (None, None) => {
                    places.get(&place).or(item.guess.as_ref()).unwrap_or(&place).clone()
                }
            };
            // Another device was paired in this place.
            if let Some(mut other) = known.take_if(|d| d.id != id) {
                if other.id == place {
                    // The same one, which only now said what it is.
                    other.id.clone_from(&id);
                }
                retire(gone, other);
            }
            if known.is_none() {
                known = gone.iter().position(|d| d.id == id).map(|at| gone.remove(at));
            }
            if known.is_none() && item.name.is_none() && item.kind == DeviceKind::Other {
                continue; // something is connected, but nothing is known about it yet
            }
            let mut device = known.unwrap_or_else(|| DeviceState {
                id,
                name: format!("Wireless {}", noun(item.kind)),
                kind: item.kind,
                link: item.link,
                status: Status::Checking,
                level: None,
                coarse: item.coarse,
                alert: AlertRule::default(),
                lights: None,
                borrowed: None,
                power: Default::default(),
            });
            if let Some(name) = item.name {
                device.name = name;
            }
            device.link = item.link;
            if item.reading.percent.is_some() {
                device.coarse = item.coarse;
            }
            let previous = device.status;
            device.apply(item.reading, now);
            // One lost answer is normal; do not alarm anyone yet.
            if device.status == Status::NoReading && self.misses + 1 < PATIENCE {
                device.status = match previous {
                    Status::Active | Status::NoReading => previous,
                    _ => Status::Checking,
                };
            }
            self.devices.push((item.slot, device));
        }
        // Devices this poll said nothing about.
        for (slot, mut device) in before {
            if !failed && self.is_fallback() {
                // It does not tell whether the device or its receiver is gone.
                retire(gone, device);
                continue;
            }
            if !failed {
                device.status = Status::Disconnected;
            } else if self.misses + 1 >= PATIENCE {
                device.status = Status::NoReading;
            }
            self.devices.push((slot, device));
        }
        let reached = [Status::Active, Status::PluggedIn];
        let active = self.devices.iter().any(|(_, d)| reached.contains(&d.status)) && !failed;
        self.misses = if active { 0 } else { self.misses + 1 };
    }

    fn wait(&self) -> Duration {
        let has = |status| self.devices.iter().any(|(_, d)| d.status == status);
        let seconds = if self.misses == 0 {
            // Levels move slowly.
            let charging = |d: &DeviceState| d.status == Status::Active && d.is_charging();
            if self.devices.iter().any(|(_, d)| charging(d)) { 60 } else { 300 }
        } else if let Some(wait) = SETTLE.get(self.misses - 1) {
            *wait
        } else if has(Status::Asleep) && self.driver.listens() {
            60
        } else if has(Status::Asleep) || has(Status::Disconnected) || has(Status::Unavailable) {
            120
        } else {
            // Queries can wake a device: back off.
            (60 << (self.misses - SETTLE.len() - 1).min(4)).min(600)
        };
        Duration::from_secs(seconds)
    }
}

fn describe((vid, pid): (u16, u16), infos: &[&HidInfo], locked: bool) -> DeviceState {
    let borrowed = infos.iter().find_map(|i| borrowed::name(i));
    let product = infos.iter().map(|i| i.product.trim()).find(|p| !p.is_empty()).or(borrowed);
    let known = catalog::known(vid, pid);
    let bluetooth = infos.iter().any(|i| i.bus == Bus::Bluetooth);
    let name = match (&known, product) {
        (Some(known), _) => known.name.to_owned(),
        (None, Some(product)) => product.to_owned(),
        (None, None) => format!("Device {vid:04X}:{pid:04X}"),
    };
    let kind = known
        .as_ref()
        .map_or_else(|| catalog::guess_kind(product.unwrap_or_default(), infos), |k| k.kind);
    let unread = bluetooth || known.is_some_and(|k| k.unread_battery);
    DeviceState {
        id: format!("{vid:04x}:{pid:04x}"),
        name,
        kind,
        link: match (bluetooth, unread, locked) {
            (true, ..) => Link::Bluetooth,
            (_, true, _) => Link::Receiver,
            (_, _, true) => Link::Unknown,
            _ => Link::Usb,
        },
        status: match (locked, unread) {
            (true, _) => Status::InUseElsewhere,
            (_, true) => Status::Unsupported,
            _ => Status::PluggedIn,
        },
        level: None,
        coarse: false,
        alert: AlertRule::default(),
        lights: None,
        borrowed: None,
        power: Default::default(),
    }
}

fn describe_part(part: &Part) -> DeviceState {
    DeviceState {
        id: part.id.clone(),
        name: part.name.clone(),
        kind: part.kind,
        link: Link::Inside,
        status: Status::PluggedIn,
        level: None,
        coarse: false,
        alert: AlertRule::default(),
        lights: None,
        borrowed: None,
        power: Default::default(),
    }
}

fn noun(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "mouse",
        DeviceKind::Keyboard => "keyboard",
        DeviceKind::Headset => "headset",
        DeviceKind::Gamepad => "controller",
        _ => "device",
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use anyhow::bail;
    use hub_core::{BatteryReading, Outcome};
    use hub_transport::HidDevice;

    use super::*;

    #[derive(Default)]
    struct Fake {
        infos: Vec<HidInfo>,
        blocked: Vec<(u16, u16)>,
    }

    impl HidTransport for Fake {
        fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
            Ok(self.infos.clone())
        }
        fn open(&self, _: &HidInfo) -> Result<Box<dyn HidDevice>> {
            bail!("no hardware")
        }
        fn blocked(&self, _: &[HidInfo]) -> Vec<(u16, u16)> {
            self.blocked.clone()
        }
    }

    fn hid(path: &str, vid: u16, pid: u16, usage_page: u16, usage: u16) -> HidInfo {
        HidInfo {
            path: path.into(),
            vid,
            pid,
            bus: Bus::Usb,
            interface: 0,
            usage_page,
            usage,
            ..Default::default()
        }
    }

    fn mouse(path: &str) -> HidInfo {
        hid(path, 0x1D57, 0xFA60, 0x000A, 0)
    }

    fn found(reading: BatteryReading) -> Result<Vec<Found>> {
        Ok(vec![Found {
            slot: "mouse".into(),
            unit: None,
            name: None,
            kind: DeviceKind::Mouse,
            link: Link::Receiver,
            reading,
            guess: None,
            coarse: false,
        }])
    }

    fn poller(infos: Vec<HidInfo>) -> (Poller, Fake) {
        let mut poller = Poller::default();
        let mut fake = Fake { infos, ..Default::default() };
        poller.scan(&mut fake).unwrap();
        (poller, fake)
    }

    const FULL: BatteryReading =
        BatteryReading { outcome: Outcome::Fresh, percent: Some(90), charging: Some(false) };

    #[test]
    fn lists_every_physical_device_once() {
        let (mut poller, mut fake) = poller(vec![
            mouse("a"),
            hid("b", 0x1D57, 0xFA60, 1, 2),
            hid("c", 0x3142, 0xA008, 0x0C, 1),
            hid("d", 0x3142, 0xA008, 0x0C, 2),
            hid("e", 0x040B, 0x0897, 0x0C, 1),
        ]);
        fake.blocked = vec![(0xAA88, 0x8666), (0x3142, 0xA008)];
        poller.scan(&mut fake).unwrap();
        assert_eq!(poller.sources.len(), 1);
        let others: Vec<_> = poller.others.iter().map(|d| (d.id.as_str(), d.status)).collect();
        assert_eq!(
            others,
            [
                ("040b:0897", Status::Unsupported),
                ("3142:a008", Status::PluggedIn),
                ("aa88:8666", Status::InUseElsewhere),
            ]
        );
    }

    #[test]
    fn an_unplugged_device_keeps_its_level_and_comes_back() {
        let (mut poller, mut fake) = poller(vec![mouse("a")]);
        poller.sources[0].apply(found(FULL), &mut Vec::new(), &mut Places::new(), 100);
        let infos = std::mem::take(&mut fake.infos);
        poller.scan(&mut fake).unwrap();
        let devices = poller.snapshot().devices;
        assert_eq!((devices.len(), devices[0].status), (1, Status::Disconnected));
        assert_eq!(devices[0].level.unwrap().read_at, 100);

        fake.infos = infos;
        poller.scan(&mut fake).unwrap();
        let asleep = BatteryReading::missing(Outcome::Asleep);
        poller.sources[0].apply(found(asleep), &mut Vec::new(), &mut Places::new(), 200);
        let devices = poller.snapshot().devices;
        assert_eq!((devices.len(), devices[0].status), (1, Status::Asleep));
        assert_eq!(devices[0].level.unwrap().read_at, 100);
    }

    #[test]
    fn a_device_known_from_before_is_checked_not_called_disconnected() {
        let (mut poller, mut fake) = poller(vec![mouse("a")]);
        poller.sources[0].apply(found(FULL), &mut Vec::new(), &mut Places::new(), 100);
        let mut next = Poller { gone: poller.snapshot().devices, ..Default::default() };
        next.scan(&mut fake).unwrap();
        let devices = next.snapshot().devices;
        assert_eq!((devices.len(), devices[0].status), (1, Status::Checking));
        assert_eq!(devices[0].level.unwrap().read_at, 100);
    }

    #[test]
    fn identical_units_keep_distinct_ids_when_one_leaves() {
        let (mut poller, mut fake) = poller(vec![mouse("a"), mouse("b")]);
        let keys = |p: &Poller| p.sources.iter().map(|s| s.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&poller), ["1d57:fa60", "1d57:fa60#2"]);
        fake.infos.remove(0);
        poller.scan(&mut fake).unwrap();
        assert_eq!(keys(&poller), ["1d57:fa60#2"]);
        fake.infos.push(mouse("c"));
        poller.scan(&mut fake).unwrap();
        assert_eq!(keys(&poller), ["1d57:fa60#2", "1d57:fa60"]);
    }

    #[test]
    fn reports_silence_only_after_repeated_misses_then_backs_off() {
        let (mut poller, _) = poller(vec![mouse("a")]);
        let source = &mut poller.sources[0];
        source.apply(found(FULL), &mut Vec::new(), &mut Places::new(), 1);
        assert_eq!(source.wait().as_secs(), 300);
        let mut waits = Vec::new();
        let mut statuses = Vec::new();
        for _ in 0..10 {
            source.apply(Err(anyhow::anyhow!("busy")), &mut Vec::new(), &mut Places::new(), 2);
            waits.push(source.wait().as_secs());
            statuses.push(source.devices[0].1.status);
        }
        assert_eq!(waits, [3, 5, 10, 15, 60, 120, 240, 480, 600, 600]);
        assert_eq!(statuses[..3], [Status::Active, Status::Active, Status::NoReading]);
        source.apply(found(FULL), &mut Vec::new(), &mut Places::new(), 3);
        assert_eq!((source.devices[0].1.status, source.misses), (Status::Active, 0));
    }

    fn unit(slot: &str, unit: &str, reading: BatteryReading) -> Found {
        let mut found = found(reading).unwrap().remove(0);
        found.slot = slot.into();
        found.unit = Some(unit.into());
        found
    }

    #[test]
    fn a_mouse_on_its_cable_and_its_receiver_is_one_device() {
        let (mut poller, mut fake) = poller(vec![mouse("a"), mouse("b")]);
        let mut gone = Vec::new();
        let charging = BatteryReading::fresh(Some(40), Some(true));
        let asleep = BatteryReading::missing(Outcome::Asleep);
        poller.sources[0].apply(Ok(vec![unit("1", "m", FULL)]), &mut gone, &mut Places::new(), 100);
        poller.sources[0].apply(
            Ok(vec![unit("1", "m", asleep)]),
            &mut gone,
            &mut Places::new(),
            200,
        );
        poller.sources[1].apply(
            Ok(vec![unit("255", "m", charging)]),
            &mut gone,
            &mut Places::new(),
            200,
        );
        let devices = poller.snapshot().devices;
        assert_eq!((devices.len(), devices[0].status), (1, Status::Active));
        assert_eq!(devices[0].level.unwrap().percent, 40);

        // Without the cable the receiver speaks for it again, and the newest level stays.
        fake.infos.pop();
        poller.scan(&mut fake).unwrap();
        let devices = poller.snapshot().devices;
        assert_eq!((devices.len(), devices[0].status), (1, Status::Asleep));
        assert_eq!(devices[0].level.unwrap().percent, 40);
    }

    #[test]
    fn a_keyboard_is_one_device_on_its_cable_and_its_receiver() {
        let hid = |path, pid| HidInfo { interface: 2, ..hid(path, 0x3151, pid, 0xFFFF, 2) };
        let (receiver, cable) = (hid("a", 0x4011), hid("b", 0x4015));
        let apply = |poller: &mut Poller, at: usize, unit: Option<&str>, reading, now| {
            let mut found = found(reading).unwrap().remove(0);
            found.slot = "keyboard".into();
            found.unit = unit.map(Into::into);
            found.name = unit.map(|_| "K86".into());
            found.kind = DeviceKind::Keyboard;
            found.guess = unit.is_none().then(|| "3151:4015".into());
            found.link = if at == 0 { Link::Receiver } else { Link::Usb };
            poller.sources[at].apply(Ok(vec![found]), &mut poller.gone, &mut poller.places, now);
            poller.sources[at].polled = true;
        };
        let list = |poller: &Poller| {
            let devices = poller.snapshot().devices.into_iter();
            devices
                .map(|d| (d.id, d.status, d.link, d.level.map(|l| l.percent)))
                .collect::<Vec<_>>()
        };
        let id = "3151:4015".to_string();
        let off = BatteryReading::missing(Outcome::Offline);
        let wired = BatteryReading::missing(Outcome::Wired);

        let (mut poller, mut fake) = poller(vec![receiver]);
        apply(&mut poller, 0, Some(&id), FULL, 1);
        assert_eq!(list(&poller), [(id.clone(), Status::Active, Link::Receiver, Some(90))]);

        let plugged = (id.clone(), Status::PluggedIn, Link::Usb, Some(90));
        fake.infos.push(cable);
        poller.scan(&mut fake).unwrap();
        apply(&mut poller, 0, None, off, 2);
        apply(&mut poller, 1, Some(&id), wired, 2);
        assert_eq!(list(&poller), std::slice::from_ref(&plugged));

        // The receiver was asked too early. It is asked again soon, but not forever.
        let wait = |poller: &Poller| poller.sources[0].due.duration_since(Instant::now());
        apply(&mut poller, 0, Some(&id), FULL, 2);
        let now = unix_now();
        poller.sources[0].due = Instant::now() + RESCAN;
        poller.appeared.insert("3151:4015".into(), now - PLUGGING);
        poller.ask_receivers_again(now);
        assert!(wait(&poller) > PLUGGING_WAIT);
        poller.appeared.insert("3151:4015".into(), now);
        poller.ask_receivers_again(now);
        assert!(wait(&poller) <= PLUGGING_WAIT);
        apply(&mut poller, 0, None, off, 3);
        assert_eq!(list(&poller), std::slice::from_ref(&plugged));

        // After a restart, the receiver still knows whose place it is.
        let mut next = Poller::known(poller.snapshot().devices, poller.places.clone(), None);
        next.scan(&mut fake).unwrap();
        apply(&mut next, 0, None, off, 3);
        apply(&mut next, 1, Some(&id), wired, 3);
        assert_eq!(list(&next), std::slice::from_ref(&plugged));

        // The receiver can answer before the cable, and then says nothing.
        let mut early = Poller::known(Vec::new(), poller.places.clone(), None);
        early.scan(&mut fake).unwrap();
        early.sources[0].polled = true;
        apply(&mut early, 1, Some(&id), wired, 3);
        assert!(early.snapshot().unknown.is_empty());

        // The same without ever having been wireless.
        let mut new = Poller::default();
        new.scan(&mut fake).unwrap();
        apply(&mut new, 0, None, off, 1);
        apply(&mut new, 1, Some(&id), wired, 1);
        assert_eq!(list(&new), [(id, Status::PluggedIn, Link::Usb, None)]);
        assert!(!new.places.contains_key("3151:4011:keyboard"), "only a guess");

        // Another keyboard connects to the receiver.
        apply(&mut next, 0, Some("rongyuan:1"), FULL, 4);
        let other = ("rongyuan:1".to_string(), Status::Active, Link::Receiver, Some(90));
        assert_eq!(list(&next), [other, plugged]);
    }

    #[test]
    fn a_device_that_says_late_what_it_is_stays_one_device() {
        let (mut poller, _) = poller(vec![mouse("a")]);
        let (mut gone, mut places) = (Vec::new(), Places::new());
        let source = &mut poller.sources[0];
        source.apply(found(FULL), &mut gone, &mut places, 1);
        assert_eq!(source.devices[0].1.id, "1d57:fa60:mouse");
        source.apply(Ok(vec![unit("mouse", "m", FULL)]), &mut gone, &mut places, 2);
        assert_eq!((source.devices.len(), &*source.devices[0].1.id), (1, "m"));
        assert!(gone.is_empty());
    }

    struct Extra;

    impl Driver for Extra {
        fn matches(&self, _: &HidInfo, _: &[HidInfo]) -> bool {
            false
        }
        fn poll(&self, _: &dyn HidTransport, _: &HidInfo, _: &[HidInfo]) -> Result<Vec<Found>> {
            found(FULL)
        }
    }

    #[test]
    fn what_the_fallback_finds_replaces_the_bare_product() {
        let product = hid("a", 0x373E, 0x0042, 1, 2);
        let mut poller = Poller { fallback: Some(&Extra), ..Default::default() };
        let mut fake = Fake { infos: vec![product], ..Default::default() };
        poller.scan(&mut fake).unwrap();
        let ids = |p: &Poller| {
            let devices = p.snapshot().devices.into_iter();
            devices.map(|d| (d.id, d.status)).collect::<Vec<_>>()
        };
        assert_eq!(ids(&poller), []);
        assert_eq!(poller.snapshot().unknown.len(), 1);
        let mut apply = |found| {
            let source = &mut poller.sources[0];
            source.apply(Ok(found), &mut poller.gone, &mut poller.places, 1);
            source.polled = true;
            ids(&poller)
        };
        let id = "373e:0042:x".to_string();
        assert_eq!(apply(vec![unit("x", &id, FULL)]), [(id.clone(), Status::Active)]);
        assert_eq!(apply(vec![]), [(id, Status::Disconnected)]);
    }

    #[test]
    fn a_silent_slot_keeps_its_device_and_a_new_pairing_replaces_it() {
        let (mut poller, _) = poller(vec![mouse("a")]);
        let mut gone = Vec::new();
        let source = &mut poller.sources[0];
        let silent = || Found {
            kind: DeviceKind::Other,
            unit: None,
            ..unit("1", "", BatteryReading::missing(Outcome::Asleep))
        };
        source.apply(Ok(vec![silent()]), &mut gone, &mut Places::new(), 1);
        assert!(source.devices.is_empty(), "nothing is known about it yet");
        source.apply(Ok(vec![unit("1", "old", FULL)]), &mut gone, &mut Places::new(), 2);
        source.apply(Ok(vec![silent()]), &mut gone, &mut Places::new(), 3);
        assert_eq!((&*source.devices[0].1.id, source.devices[0].1.status), ("old", Status::Asleep));
        source.apply(Ok(vec![unit("1", "new", FULL)]), &mut gone, &mut Places::new(), 4);
        assert_eq!((source.devices.len(), &*source.devices[0].1.id), (1, "new"));
        assert_eq!((&*gone[0].id, gone[0].status), ("old", Status::Disconnected));
        source.apply(Ok(vec![unit("2", "old", FULL)]), &mut gone, &mut Places::new(), 5);
        assert!(gone.is_empty());
        let statuses: Vec<_> = source.devices.iter().map(|(_, d)| (&*d.id, d.status)).collect();
        assert_eq!(statuses, [("old", Status::Active), ("new", Status::Disconnected)]);
    }

    #[test]
    fn a_product_without_a_battery_is_still_listed() {
        let (mut poller, _) = poller(vec![mouse("a")]);
        assert!(poller.snapshot().unknown.is_empty());
        for _ in 0..2 {
            assert!(poller.snapshot().unknown.is_empty(), "not sure yet");
            poller.sources[0].apply(Ok(Vec::new()), &mut Vec::new(), &mut Places::new(), 1);
            poller.sources[0].polled = true;
        }
        let Snapshot { devices, unknown, .. } = poller.snapshot();
        assert_eq!((devices.len(), unknown.len()), (0, 1));
        assert_eq!(unknown[0].status, Status::PluggedIn);
    }

    #[test]
    fn a_product_that_replaces_a_wireless_mouse_is_its_cable() {
        let wired = |path| hid(path, 0x1D57, 0x0001, 1, 2);
        let (mut poller, mut fake) = poller(vec![mouse("a")]);
        let now = unix_now();
        let apply = |poller: &mut Poller, reading, at| {
            let source = &mut poller.sources[0];
            source.apply(found(reading), &mut poller.gone, &mut poller.places, at);
            source.polled = true;
            poller.learn_cables();
        };
        let list = |poller: &Poller| {
            let Snapshot { devices, unknown, .. } = poller.snapshot();
            let devices = devices.into_iter().map(|d| (d.id.clone(), d.is_charging()));
            (devices.collect::<Vec<_>>(), unknown.len())
        };
        let id = "1d57:fa60:mouse".to_string();
        apply(&mut poller, FULL, now);
        fake.infos.push(wired("b"));
        poller.scan(&mut fake).unwrap();
        assert_eq!(list(&poller), (vec![(id.clone(), false)], 1));
        apply(&mut poller, BatteryReading::missing(Outcome::Asleep), now + 5);
        assert_eq!(list(&poller), (vec![(id.clone(), true)], 0));

        // It is remembered, also for a start with the cable in.
        let mut next = Poller::known(poller.snapshot().devices, poller.places.clone(), None);
        next.scan(&mut fake).unwrap();
        apply(&mut next, BatteryReading::missing(Outcome::Asleep), now + 10);
        assert_eq!(list(&next), (vec![(id.clone(), true)], 0));

        // Both in use at the same time: two mice after all.
        apply(&mut poller, FULL, now + 500);
        assert_eq!(list(&poller), (vec![(id.clone(), false)], 1));
        apply(&mut poller, BatteryReading::missing(Outcome::Asleep), now + 900);
        assert_eq!(list(&poller), (vec![(id, false)], 1));

        // One that was there from the start is not taken for a cable.
        let mut other = Poller::default();
        other.scan(&mut fake).unwrap();
        apply(&mut other, FULL, now);
        apply(&mut other, BatteryReading::missing(Outcome::Asleep), now + 5);
        assert_eq!(list(&other).1, 1);
    }

    #[test]
    fn lights_belong_to_the_device_that_the_list_shows() {
        let pad = hid("a", 0x054C, 0x05C4, 1, 5);
        let (mut poller, _) = poller(vec![pad, hid("b", 0x26CE, 0x01A2, 1, 0)]);
        let ids = |p: &Poller| {
            let targets = p.light_targets(&p.snapshot(), &borrowed::Outcome::default());
            targets.into_iter().map(|t| (t.id, t.online)).collect::<Vec<_>>()
        };
        assert_eq!(ids(&poller), [("26ce:01a2".to_string(), true)]);
        poller.sources[0].apply(found(FULL), &mut Vec::new(), &mut Places::new(), 1);
        let (pad, board) = ("054c:05c4:mouse".to_string(), "26ce:01a2".to_string());
        assert_eq!(ids(&poller), [(pad.clone(), true), (board.clone(), true)]);
        let off = BatteryReading::missing(Outcome::Offline);
        poller.sources[0].apply(found(off), &mut Vec::new(), &mut Places::new(), 2);
        assert_eq!(ids(&poller), [(pad, false), (board, true)]);
    }

    #[test]
    fn offers_the_controllers_of_openrgb_only_where_they_are_needed() {
        // The board has a driver here, although the list has it too.
        let strip = hid("a", 0x1E71, 0x2001, 0xFF00, 1);
        assert!(borrowed::name(&strip).is_some());
        let (poller, _) = poller(vec![strip, hid("b", 0x26CE, 0x01A2, 1, 0)]);
        let keyboard = HidInfo { interface: 2, ..hid("c", 0x3151, 0x4015, 0xFFFF, 2) };
        assert!(borrowed::name(&keyboard).is_some() && has_own_lights(&keyboard));
        let (id, board) = ("1e71:2001".to_string(), "26ce:01a2".to_string());
        let devices = poller.snapshot().devices;
        let offers: Vec<_> = devices.iter().map(|d| (&d.id, d.borrowed.is_some())).collect();
        assert_eq!(offers, [(&id, true), (&board, false)]);
        let product = (0x1E71, 0x2001);
        assert_eq!(poller.borrowable(), Present::from([(product, vec!["a".to_string()])]));

        let part = Part {
            id: hub_ipc::usb::part_id(product.0, product.1),
            name: "Hub".into(),
            kind: DeviceKind::Lighting,
            effects: Vec::new(),
            zones: Vec::new(),
            remembers: false,
            streams: true,
        };
        let states = BTreeMap::from([(product, BorrowedState::On)]);
        let outcome = borrowed::Outcome { run: 1, states, parts: vec![part] };
        let mut snapshot = poller.snapshot();
        attach_borrowed(&outcome, &mut snapshot.devices);
        assert_eq!(snapshot.devices[0].borrowed.as_ref().unwrap().state, BorrowedState::On);
        let targets = poller.light_targets(&snapshot, &outcome);
        assert_eq!(targets.iter().map(|t| &t.id).collect::<Vec<_>>(), [&board, &id]);
        assert!(targets[1].part.is_some());
    }

    #[test]
    fn a_failing_open_is_not_retried_in_a_tight_loop() {
        let (mut poller, fake) = poller(vec![mouse("a")]);
        let now = Instant::now();
        assert!(poller.poll_next(&fake, now, &|_| {}));
        assert!(!poller.poll_next(&fake, now, &|_| {}));
        assert!(poller.next_due().unwrap() > now);
    }

    #[test]
    fn publishing_the_same_snapshot_wakes_nobody() {
        let state = State {
            revision: 1,
            snapshot: Snapshot::default(),
            lights: Default::default(),
            borrowed: Default::default(),
            store: Store::in_memory(),
        };
        let shared = Shared::new((Mutex::new(state), Condvar::new()));
        publish(&shared, Snapshot::default());
        assert_eq!(shared.0.lock().unwrap().revision, 1);
        publish(&shared, Snapshot { scanning: true, ..Default::default() });
        assert_eq!(shared.0.lock().unwrap().revision, 2);
    }
}
