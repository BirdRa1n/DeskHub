//! Learns from each device how long its battery lasts in use and how fast it charges.
//!
//! Only what was seen counts: time without readings is not use, and there is no estimate until
//! a fair part of a battery went by. Newer use weighs more, as batteries age and habits change.

use hub_core::{Charge, DeviceState, Power, Status};
use serde::{Deserialize, Serialize};

/// Readings further apart than this do not prove that the device was in use in between.
const IN_USE: u64 = 600;
/// How often the time of a running charge is written down.
const STEP: u64 = 300;
/// A charge that nobody watched for longer than this is another one.
const UNWATCHED: u64 = 3600;
/// Shorter breaks are a loose cable.
const BREAK: u64 = 120;
/// A level still counts as the one from before a charge.
const RECENT: u64 = 2 * 3600;
/// A level still counts as the one from after a charge.
const SETTLED: u64 = 1800;
const MIN_USE: u64 = 3600;
const KEPT_CHARGES: usize = 20;

/// Seconds that went with a change of the level, in percent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Pace {
    seconds: u64,
    percent: u64,
}

impl Pace {
    fn add(&mut self, seconds: u64, percent: u64) {
        if self.percent >= 100 {
            (self.seconds, self.percent) = (self.seconds / 2, self.percent / 2);
        }
        self.seconds += seconds;
        self.percent += percent;
    }

    /// Seconds for `percent`.
    fn time(self, percent: u8, enough: u64) -> Option<u64> {
        (self.percent >= enough).then(|| self.seconds * u64::from(percent) / self.percent)
    }
}

/// One discharge, from the first level to the lowest so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Run {
    first: u8,
    low: u8,
    used: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Learned {
    discharge: Pace,
    charge: Pace,
    run: Option<Run>,
    /// Time of the last reading in use.
    read_at: u64,
    /// The running charge. `to` is when it was last seen.
    charging: Option<Charge>,
    /// When the running charge reached 100%, if the device said so.
    full_at: Option<u64>,
    /// Finished charges, newest last.
    charges: Vec<Charge>,
    /// The level after the last charge is still to come.
    settling: bool,
    pub told_charged: bool,
    pub told_early: bool,
}

impl Learned {
    pub fn update(&mut self, device: &DeviceState, now: u64) {
        let Some(level) = device.level else { return };
        match device.status {
            // They tell nothing about the device itself.
            Status::Checking | Status::NoReading | Status::InUseElsewhere => return,
            _ if device.is_charging() => return self.on_charger(device, now),
            _ => {}
        }
        let active = device.status == Status::Active;
        if let Some(charge) = self.charging.take() {
            self.finish(charge, now);
        }
        if !active {
            return;
        }
        if std::mem::take(&mut self.settling)
            && let Some(last) = self.charges.last_mut().filter(|c| c.to + SETTLED >= now)
        {
            last.after = Some(level.percent);
            let last = *last;
            self.learn_charge(last);
        }
        let step = level.read_at.saturating_sub(self.read_at);
        self.read_at = self.read_at.max(level.read_at);
        // More than noise: it was charged while nobody looked.
        let rise = if device.coarse { 15 } else { 5 };
        match &mut self.run {
            Some(run) if level.percent < run.low.saturating_add(rise) => {
                run.low = run.low.min(level.percent);
                if step <= IN_USE {
                    run.used += step;
                }
            }
            _ => {
                self.end_run();
                self.run = Some(Run { first: level.percent, low: level.percent, used: 0 });
                self.told_early = false;
            }
        }
    }

    fn on_charger(&mut self, device: &DeviceState, now: u64) {
        let Some(level) = device.level else { return };
        self.end_run();
        self.told_early = false;
        if let Some(old) = self.charging.take_if(|c| c.to + UNWATCHED < now) {
            self.finish(old, now);
        }
        // On a cable that hides the level, it is the one from before.
        let current = device.status == Status::Active;
        let mut charge = self.charging.take().unwrap_or_else(|| {
            if let Some(last) = self.charges.pop_if(|c| c.to + BREAK >= now) {
                self.settling = false;
                return last;
            }
            (self.full_at, self.told_charged) = (None, false);
            let before = (current || level.read_at + RECENT >= now).then_some(level.percent);
            Charge { from: now, to: now, before, after: None }
        });
        if charge.to + STEP <= now {
            charge.to = now;
        }
        if current {
            charge.after = Some(level.percent);
            if level.percent == 100 && self.full_at.is_none() {
                self.full_at = Some(now);
            }
        }
        self.charging = Some(charge);
    }

    fn end_run(&mut self) {
        if let Some(run) = self.run.take() {
            self.discharge.add(run.used, u64::from(run.first - run.low));
        }
    }

    fn finish(&mut self, mut charge: Charge, now: u64) {
        if charge.to + 2 * STEP >= now {
            charge.to = now;
        }
        if charge.seconds() < 60 {
            return;
        }
        self.settling = charge.after.is_none();
        self.charges.push(charge);
        if self.charges.len() > KEPT_CHARGES {
            self.charges.remove(0);
        }
        if !self.settling {
            self.learn_charge(charge);
        }
    }

    fn learn_charge(&mut self, charge: Charge) {
        let (Some(before), Some(after)) = (charge.before, charge.after) else { return };
        // Nobody knows how long ago a battery that is found full got there.
        let end = if after == 100 { self.full_at } else { Some(charge.to) };
        if let Some(end) = end.filter(|_| after > before) {
            self.charge.add(end.saturating_sub(charge.from), u64::from(after - before));
        }
    }

    pub fn power(&self, device: &DeviceState) -> Power {
        let Some(level) = device.level else { return Power::default() };
        let mut discharge = self.discharge;
        if let Some(run) = self.run {
            discharge.seconds += run.used;
            discharge.percent += u64::from(run.first - run.low);
        }
        let enough = if device.coarse { 20 } else { 10 };
        let full_use = discharge.time(100, enough).filter(|_| discharge.seconds >= MIN_USE);
        let charging = self.charging.filter(|_| device.is_charging());
        let full_at = charging.filter(|_| !device.is_charged()).and_then(|charge| {
            let (percent, at) = match device.status {
                Status::Active => (level.percent, level.read_at),
                _ => (charge.before?, charge.from),
            };
            Some(at + self.charge.time(100 - percent.min(100), 10)?)
        });
        Power {
            charging_since: charging.map(|c| c.from),
            last_charge: self.charges.last().copied(),
            use_left: full_use
                .filter(|_| !device.is_charging())
                .map(|full| full * u64::from(level.percent) / 100),
            full_use,
            full_at,
        }
    }

    /// How long the running charge took to get full, when that is news.
    pub fn charged(&mut self, device: &DeviceState, now: u64) -> Option<(u64, bool)> {
        let charge = self.charging.filter(|_| device.is_charging() && !self.told_charged)?;
        let expected = self.power(device).full_at.filter(|_| device.status == Status::PluggedIn);
        let said = self.full_at.filter(|_| device.is_charged());
        let at = said.or(expected.filter(|at| *at <= now))?;
        self.told_charged = true;
        let was_full = charge.before.is_none_or(|percent| percent >= 100);
        (!was_full).then(|| (at.saturating_sub(charge.from), said.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use hub_core::{BatteryReading, DeviceKind, Link, Outcome};

    use super::*;

    const NOW: u64 = 1_800_000_000;

    struct Bench(Learned, DeviceState);

    impl Bench {
        fn new() -> Self {
            let device = DeviceState {
                id: "x".into(),
                name: "x".into(),
                kind: DeviceKind::Mouse,
                link: Link::Receiver,
                status: Status::Checking,
                level: None,
                coarse: false,
                alert: Default::default(),
                lights: None,
                borrowed: None,
                power: Default::default(),
            };
            Self(Learned::default(), device)
        }

        fn see(&mut self, reading: BatteryReading, at: u64) -> Power {
            self.1.apply(reading, NOW + at);
            self.0.update(&self.1, NOW + at);
            self.0.power(&self.1)
        }

        fn level(&mut self, percent: u8, at: u64) -> Power {
            self.see(BatteryReading::fresh(Some(percent), Some(false)), at)
        }

        fn charging(&mut self, percent: u8, at: u64) -> Power {
            self.see(BatteryReading::fresh(Some(percent), Some(true)), at)
        }
    }

    const WIRED: BatteryReading =
        BatteryReading { outcome: Outcome::Wired, percent: None, charging: None };

    #[test]
    fn learns_the_time_of_use_and_ignores_the_time_away() {
        let mut b = Bench::new();
        // 1% every 10 minutes, read every 5.
        for i in 0..=18 {
            let power = b.level(90 - (i / 2) as u8, i * 300);
            assert_eq!(power.use_left, None, "9% is not enough");
        }
        // A night asleep.
        b.see(BatteryReading::missing(Outcome::Asleep), 6000);
        b.level(81, 40_000);
        b.level(81, 40_300);
        let power = b.level(80, 40_600);
        // 6000 s of use for 10%.
        assert_eq!((power.full_use, power.use_left), (Some(60_000), Some(48_000)));
    }

    #[test]
    fn learns_from_a_cable_that_hides_the_level() {
        let mut b = Bench::new();
        b.level(40, 0);
        for at in (100..=3700).step_by(300) {
            assert_eq!(b.see(WIRED, at).charging_since, Some(NOW + 100));
        }
        b.see(BatteryReading::missing(Outcome::Offline), 3700);
        let power = b.level(80, 3710);
        let charge = Charge { from: NOW + 100, to: NOW + 3700, before: Some(40), after: Some(80) };
        assert_eq!((power.charging_since, power.last_charge), (None, Some(charge)));

        // 90 s for 1%: the next one can be foreseen, and is announced once.
        b.level(60, 9000);
        let power = b.see(WIRED, 9100);
        assert_eq!(power.full_at, Some(NOW + 9100 + 3600));
        assert_eq!(b.0.charged(&b.1, NOW + 12_000), None);
        assert_eq!(b.0.charged(&b.1, NOW + 12_700), Some((3600, false)));
        assert_eq!(b.0.charged(&b.1, NOW + 12_800), None);
    }

    #[test]
    fn a_full_battery_teaches_only_when_the_device_says_when() {
        let mut b = Bench::new();
        b.charging(50, 0);
        b.charging(100, 3000);
        assert_eq!(b.0.charged(&b.1, NOW + 3000), Some((3000, true)));
        b.charging(100, 6000);
        b.level(100, 6300);
        assert_eq!(b.0.charge, Pace { seconds: 3000, percent: 50 });

        let mut b = Bench::new();
        b.level(50, 0);
        b.see(WIRED, 10);
        b.see(WIRED, 3000);
        b.level(100, 3010);
        assert_eq!(b.0.charge, Pace::default());
        assert_eq!(b.0.charges.last().unwrap().after, Some(100));
    }

    #[test]
    fn a_loose_cable_is_one_charge_and_a_restart_does_not_invent_time() {
        let mut b = Bench::new();
        b.level(50, 0);
        b.see(WIRED, 10);
        b.see(WIRED, 1000);
        b.see(BatteryReading::missing(Outcome::Offline), 1010);
        assert_eq!(b.see(WIRED, 1030).charging_since, Some(NOW + 10));
        b.see(WIRED, 1400);
        // The computer was off for a day.
        let power = b.see(WIRED, 90_000);
        assert_eq!(power.charging_since, Some(NOW + 90_000));
        assert_eq!(power.last_charge.unwrap().to, NOW + 1400);
    }

    #[test]
    fn a_rise_without_a_charger_starts_over() {
        let mut b = Bench::new();
        b.level(50, 0);
        b.level(45, 300);
        b.level(47, 600); // noise
        b.level(90, 900);
        assert_eq!(b.0.discharge, Pace { seconds: 600, percent: 5 });
        assert_eq!(b.0.run.unwrap().first, 90);
    }
}
