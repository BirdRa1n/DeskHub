//! Decides the speed of every fan, and when to give it back to the computer.
//!
//! The rules here are what keeps the computer cool, so they do not depend on who asks:
//! - Never slower than the minimum of the fan.
//! - Full speed while a sensor in use is over its limit.
//! - Back to the computer when a temperature is lost, when the fan stops, when something else
//!   changes it, when the agent falls silent, before sleep, and when this program ends.

use std::collections::{BTreeMap, BTreeSet};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use hub_core::{Fan, FanFault, FanMode, FanReport, FanRule, FanState, Sensor, percent_at};

/// How often the temperatures are read while a fan is controlled.
pub const TICK: Duration = Duration::from_secs(2);
/// The agent repeats its rules more often than this. Without them the fans go back.
pub const LEASE: Duration = Duration::from_secs(30);
/// Ticks in a row that something may fail before the fan goes back.
const PATIENCE: u8 = 3;
/// A lost temperature is tried again after this.
const RETRY: Duration = Duration::from_secs(60);
/// After the announcement of sleep nothing is controlled for this long. Time asleep counts.
const SLEEP: Duration = Duration::from_secs(60);
/// A fan slows down only after it got this much cooler, so it does not waver.
const CALM: f32 = 3.;
/// This much below the limit counts as cool again.
const COOL: f32 = 5.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanInfo {
    pub id: String,
    pub name: String,
    pub minimum: u8,
    pub guard: String,
    /// Known well enough to change its speed.
    pub writable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensorInfo {
    pub id: String,
    pub name: String,
    pub limit: Option<u8>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Speed {
    pub rpm: Option<u32>,
    pub percent: Option<u8>,
}

/// One chip or card, with fans, temperatures or both. They are numbered in the given order.
pub trait Bank {
    fn fans(&self) -> Vec<FanInfo> {
        Vec::new()
    }
    fn sensors(&self) -> Vec<SensorInfo> {
        Vec::new()
    }
    /// `None` also for what cannot be true.
    fn celsius(&mut self, sensor: usize) -> Option<f32>;
    fn speed(&mut self, _fan: usize) -> Result<Speed> {
        Ok(Speed::default())
    }
    /// The first time, it takes the fan from the computer and writes down how it was.
    fn set(&mut self, _fan: usize, _percent: u8) -> Result<()> {
        anyhow::bail!("this cannot be changed")
    }
    /// Whether the fan is still as it was set.
    fn holds(&mut self, _fan: usize) -> Result<bool> {
        Ok(false)
    }
    /// Gives the fan back to the computer. Does nothing when it was not taken.
    fn release(&mut self, _fan: usize) -> Result<()> {
        Ok(())
    }
    /// Gives back what an earlier run took and could not give back.
    fn recover(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Remembers, beyond the end of this program, what a taken fan was like. Empty after the
/// computer was off, as the fans then start on their own again.
pub trait Journal {
    fn note(&self, id: &str, original: &[u8]) -> Result<()>;
    fn noted(&self, id: &str) -> Option<Vec<u8>>;
    fn forget(&self, id: &str);
}

struct Held {
    percent: u8,
    /// The temperature that the speed goes by. Follows the real one, but down only after `CALM`.
    basis: f32,
    /// It turned since it was taken.
    spun: bool,
    /// Ticks in a row without turning.
    still: u8,
}

struct Unit {
    bank: usize,
    at: usize,
    info: FanInfo,
    mode: FanMode,
    held: Option<Held>,
    /// With the time to try again. Without one, only a new choice does.
    fault: Option<(FanFault, Option<Instant>)>,
    misses: u8,
    /// Could not be given back yet.
    owed: bool,
}

pub struct Controller {
    banks: Vec<Box<dyn Bank>>,
    units: Vec<Unit>,
    sensors: Vec<(usize, usize, SensorInfo)>,
    notes: Vec<String>,
    /// Sensors over their limit.
    hot: BTreeSet<String>,
    heard: Instant,
    asleep_until: Option<Instant>,
}

impl Controller {
    /// Also gives back what an earlier run left behind.
    pub fn new(mut banks: Vec<Box<dyn Bank>>, notes: Vec<String>, now: Instant) -> Self {
        let mut units = Vec::new();
        let mut sensors = Vec::new();
        for (bank, source) in banks.iter_mut().enumerate() {
            let owed = source.recover().map_err(|e| eprintln!("fans of before: {e:#}")).is_err();
            sensors.extend(source.sensors().into_iter().enumerate().map(|(n, s)| (bank, n, s)));
            units.extend(source.fans().into_iter().enumerate().map(|(at, info)| Unit {
                bank,
                at,
                info,
                mode: FanMode::Auto,
                held: None,
                fault: None,
                misses: 0,
                // Tried again with every tick.
                owed,
            }));
        }
        Self { banks, units, sensors, notes, hot: BTreeSet::new(), heard: now, asleep_until: None }
    }

    /// Whether `tick` has something to do.
    pub fn is_busy(&self) -> bool {
        self.units.iter().any(|u| u.mode != FanMode::Auto || u.held.is_some() || u.owed)
    }

    /// Replaces all rules, and counts as a sign of life of the agent. Rules for fans that are
    /// not here or can only be read have no effect.
    pub fn control(&mut self, rules: &[FanRule], now: Instant) -> Result<(), &'static str> {
        for rule in rules {
            rule.mode.check()?;
        }
        self.heard = now;
        for unit in self.units.iter_mut().filter(|u| u.info.writable) {
            let mode = rules.iter().find(|r| r.id == unit.info.id).map(|r| &r.mode);
            let mode = mode.unwrap_or(&FanMode::Auto);
            if unit.mode != *mode {
                unit.mode.clone_from(mode);
                (unit.fault, unit.misses) = (None, 0);
            }
        }
        self.tick(now);
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) {
        if now.saturating_duration_since(self.heard) >= LEASE {
            self.forget_rules();
        }
        if self.asleep_until.is_some_and(|until| now >= until) {
            self.asleep_until = None;
        }
        let temperatures = self.temperatures();
        let hot = !self.hot.is_empty();
        let awake = self.asleep_until.is_none();
        for unit in &mut self.units {
            let bank = &mut *self.banks[unit.bank];
            if unit.owed {
                unit.release(bank);
            }
            if unit.mode == FanMode::Auto || !awake {
                unit.release(bank);
            } else if !unit.owed {
                unit.tick(bank, &temperatures, hot, now);
            }
        }
    }

    /// Of the sensors that a rule depends on.
    fn temperatures(&mut self) -> BTreeMap<String, f32> {
        let needed: BTreeSet<_> = self.units.iter().flat_map(Unit::needs).collect();
        let mut found = BTreeMap::new();
        self.hot.retain(|id| needed.contains(id.as_str()));
        for (bank, at, info) in self.sensors.iter().filter(|s| needed.contains(s.2.id.as_str())) {
            let Some(celsius) = self.banks[*bank].celsius(*at) else { continue };
            found.insert(info.id.clone(), celsius);
            let Some(limit) = info.limit.map(f32::from) else { continue };
            if celsius >= limit {
                self.hot.insert(info.id.clone());
            } else if celsius < limit - COOL {
                self.hot.remove(&info.id);
            }
        }
        found
    }

    /// The computer is about to sleep. The agent sends its rules again afterwards.
    pub fn sleep(&mut self, now: Instant) -> bool {
        self.asleep_until = Some(now + SLEEP);
        self.release_all()
    }

    /// Whether every fan is back with the computer.
    pub fn release_all(&mut self) -> bool {
        self.forget_rules();
        for attempt in 0..10 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(50));
            }
            for unit in &mut self.units {
                unit.release(&mut *self.banks[unit.bank]);
            }
            if !self.units.iter().any(|u| u.owed) {
                return true;
            }
        }
        false
    }

    fn forget_rules(&mut self) {
        for unit in &mut self.units {
            unit.mode = FanMode::Auto;
            (unit.fault, unit.misses) = (None, 0);
        }
    }

    pub fn report(&mut self) -> FanReport {
        let sensors = self.sensors.iter().map(|(bank, at, info)| Sensor {
            id: info.id.clone(),
            name: info.name.clone(),
            celsius: self.banks[*bank].celsius(*at).map(|c| c.round().clamp(0., 255.) as u8),
            limit: info.limit,
        });
        let sensors = sensors.collect();
        let hot = !self.hot.is_empty();
        let fans = self.units.iter().map(|unit| {
            let speed = self.banks[unit.bank].speed(unit.at).unwrap_or_default();
            Fan {
                id: unit.info.id.clone(),
                name: unit.info.name.clone(),
                rpm: speed.rpm,
                percent: speed.percent,
                minimum: unit.info.minimum,
                guard: unit.info.guard.clone(),
                state: match (&unit.held, unit.fault) {
                    _ if !unit.info.writable => FanState::ReadOnly,
                    (Some(_), _) if hot => FanState::TooHot,
                    (Some(_), _) => FanState::Controlled,
                    (None, Some((fault, _))) => FanState::Fault(fault),
                    (None, None) => FanState::Auto,
                },
            }
        });
        FanReport { fans: fans.collect(), sensors, notes: self.notes.clone() }
    }
}

impl Drop for Controller {
    /// Also when this thread panics.
    fn drop(&mut self) {
        if !self.release_all() {
            eprintln!("a fan could not be given back");
        }
    }
}

impl Unit {
    /// The sensors without which it is not controlled.
    fn needs(&self) -> Vec<&str> {
        match &self.mode {
            FanMode::Auto => Vec::new(),
            FanMode::Fixed(_) => vec![&self.info.guard],
            FanMode::Curve { sensor, .. } => vec![&self.info.guard, sensor],
        }
    }

    fn release(&mut self, bank: &mut dyn Bank) {
        if self.held.take().is_none() && !self.owed {
            return;
        }
        self.owed = match bank.release(self.at) {
            Ok(()) => false,
            Err(error) => {
                eprintln!("{} could not be given back: {error:#}", self.info.id);
                true
            }
        };
    }

    fn fail(&mut self, fault: FanFault, again: Option<Instant>, bank: &mut dyn Bank) {
        self.release(bank);
        self.fault = Some((fault, again));
        self.misses = 0;
    }

    fn tick(
        &mut self,
        bank: &mut dyn Bank,
        temperatures: &BTreeMap<String, f32>,
        hot: bool,
        now: Instant,
    ) {
        match self.fault {
            Some((_, Some(again))) if now >= again => self.fault = None,
            Some(_) => return,
            None => {}
        }
        if !self.needs().iter().all(|id| temperatures.contains_key(*id)) {
            self.misses += 1;
            // A fan that was not taken yet has nothing to wait for.
            if self.held.is_none() || self.misses >= PATIENCE {
                self.fail(FanFault::SensorLost, Some(now + RETRY), bank);
            }
            return;
        }
        if let Some(held) = &mut self.held {
            let seen = bank.holds(self.at).and_then(|holds| Ok((holds, bank.speed(self.at)?)));
            let Ok((holds, speed)) = seen else {
                self.misses += 1;
                if self.misses >= PATIENCE {
                    self.fail(FanFault::SensorLost, Some(now + RETRY), bank);
                }
                return;
            };
            if !holds {
                return self.fail(FanFault::Changed, None, bank);
            }
            let turns = speed.rpm != Some(0);
            held.spun |= turns;
            held.still = if turns || !held.spun { 0 } else { held.still + 1 };
            if held.still >= PATIENCE {
                return self.fail(FanFault::Stopped, None, bank);
            }
        }
        let (percent, basis) = match &self.mode {
            FanMode::Auto => return,
            FanMode::Fixed(percent) => (*percent, 0.),
            FanMode::Curve { sensor, points } => {
                let celsius = temperatures[sensor];
                let before = self.held.as_ref().map_or(celsius, |h| h.basis);
                let basis = before.clamp(celsius, celsius + CALM);
                (percent_at(points, basis), basis)
            }
        };
        let percent = if hot { 100 } else { percent.clamp(self.info.minimum, 100) };
        if self.held.as_ref().is_none_or(|h| h.percent != percent)
            && let Err(error) = bank.set(self.at, percent)
        {
            eprintln!("{} did not take {percent}%: {error:#}", self.info.id);
            // It may have been changed halfway.
            self.owed = true;
            self.release(bank);
            self.misses += 1;
            if self.misses >= PATIENCE {
                self.fail(FanFault::Refused, None, bank);
            }
            return;
        }
        self.misses = 0;
        let (spun, still) = self.held.as_ref().map_or((false, 0), |h| (h.spun, h.still));
        self.held = Some(Held { percent, basis, spun, still });
    }
}
