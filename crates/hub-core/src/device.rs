use serde::{Deserialize, Serialize};

use crate::{
    BatteryReading, Borrowed, Desk, HelperState, Lights, Outcome, Power, Settings, Update,
};

/// When a device that is running out should say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertRule {
    /// At or below this level the device counts as low.
    pub percent: u8,
    pub notify: bool,
    /// Notify once per discharge. Otherwise again for every `REPEAT_STEP` lost.
    pub once: bool,
}

impl AlertRule {
    pub const REPEAT_STEP: u8 = 5;
    pub const MIN: u8 = 5;
    pub const MAX: u8 = 50;
}

impl Default for AlertRule {
    fn default() -> Self {
        Self { percent: 20, notify: true, once: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Gamepad,
    Microphone,
    Lighting,
    Display,
    Memory,
    Graphics,
    Cooler,
    Strip,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    Receiver,
    Usb,
    Bluetooth,
    /// A part of the computer.
    Inside,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Found, first reading still pending.
    Checking,
    Active,
    Asleep,
    Disconnected,
    Unavailable,
    NoReading,
    /// Another program opened the device exclusively.
    InUseElsewhere,
    /// Wireless, but no driver reads its battery yet.
    Unsupported,
    /// Connected by cable. With a level, it is a wireless device that charges, and the level is
    /// from before.
    PluggedIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub percent: u8,
    pub charging: Option<bool>,
    /// Unix time in seconds.
    pub read_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceState {
    /// Stable across polls and restarts.
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub link: Link,
    pub status: Status,
    /// The last known level. Current only while `status` is `Active`.
    pub level: Option<Level>,
    /// The level comes in steps of 10% or more, or is estimated from the battery voltage.
    pub coarse: bool,
    #[serde(default)]
    pub alert: AlertRule,
    /// `None` when its lights cannot be controlled.
    #[serde(default)]
    pub lights: Option<Lights>,
    /// `None` when the controllers of OpenRGB are not needed or do not know it.
    #[serde(default)]
    pub borrowed: Option<Borrowed>,
    #[serde(default)]
    pub power: Power,
}

impl DeviceState {
    /// Applies a reading, keeping the last level when there is no new one.
    pub fn apply(&mut self, reading: BatteryReading, now: u64) {
        self.status = match (reading.outcome, reading.percent) {
            (Outcome::Fresh, Some(percent)) => {
                self.level = Some(Level { percent, charging: reading.charging, read_at: now });
                Status::Active
            }
            (Outcome::Fresh, None) | (Outcome::Unavailable, _) => Status::Unavailable,
            (Outcome::Wired, _) => Status::PluggedIn,
            (Outcome::Asleep, _) => Status::Asleep,
            (Outcome::Offline, _) => Status::Disconnected,
            (Outcome::NoResponse, _) => Status::NoReading,
        };
    }

    pub fn is_charging(&self) -> bool {
        match self.status {
            Status::Active => self.level.is_some_and(|l| l.charging == Some(true)),
            Status::PluggedIn => self.is_on_cable(),
            _ => false,
        }
    }

    /// A wireless device on its cable that does not tell its level there. The level is from before.
    pub fn is_on_cable(&self) -> bool {
        self.status == Status::PluggedIn && self.level.is_some()
    }

    /// Full and still on its charger.
    pub fn is_charged(&self) -> bool {
        self.status == Status::Active
            && self.level.is_some_and(|l| l.charging == Some(true) && l.percent == 100)
    }

    pub fn is_low(&self) -> bool {
        self.status == Status::Active
            && self
                .level
                .is_some_and(|l| l.percent <= self.alert.percent && l.charging != Some(true))
    }

    pub fn needs_attention(&self) -> bool {
        self.is_low() || self.status == Status::NoReading
    }

    pub fn has_battery(&self) -> bool {
        match self.status {
            Status::InUseElsewhere => false,
            // On its cable, but read before over the air.
            Status::PluggedIn => self.level.is_some(),
            _ => true,
        }
    }
}

/// One point of the battery history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    /// Unix time in seconds.
    pub at: u64,
    pub percent: u8,
    pub charging: bool,
}

/// While a device can be read, history has a sample at least this often, in seconds.
pub const SAMPLE_INTERVAL: u64 = 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub devices: Vec<DeviceState>,
    /// Connected, but there is nothing to show or control.
    pub unknown: Vec<DeviceState>,
    /// A scan is running, so the list may still grow.
    pub scanning: bool,
    /// Devices could not be listed at all.
    pub error: Option<String>,
    pub desk: Desk,
    pub settings: Settings,
    pub helper: HelperState,
    pub update: Update,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> DeviceState {
        DeviceState {
            id: "x".into(),
            name: "x".into(),
            kind: DeviceKind::Mouse,
            link: Link::Receiver,
            status: Status::Unavailable,
            level: None,
            coarse: false,
            alert: AlertRule::default(),
            lights: None,
            borrowed: None,
            power: Power::default(),
        }
    }

    #[test]
    fn keeps_the_last_level_but_never_calls_it_current() {
        let mut d = device();
        d.apply(BatteryReading::fresh(Some(15), Some(false)), 100);
        assert!(d.is_low() && d.needs_attention());

        d.apply(BatteryReading::missing(Outcome::Asleep), 200);
        assert_eq!(d.level.map(|l| (l.percent, l.read_at)), Some((15, 100)));
        assert_eq!(d.status, Status::Asleep);
        assert!(!d.is_low(), "an old level must not raise a warning");
    }

    #[test]
    fn charging_is_never_low() {
        let mut d = device();
        d.apply(BatteryReading::fresh(Some(5), Some(true)), 1);
        assert!(d.is_charging() && !d.is_low());
        d.apply(BatteryReading::missing(Outcome::Offline), 2);
        assert!(!d.is_charging());
        d.apply(BatteryReading::missing(Outcome::Wired), 3);
        assert!(d.is_charging(), "a wireless device on its cable");
        d.level = None;
        assert!(!d.is_charging(), "perhaps it has no battery");
    }

    #[test]
    fn a_fresh_answer_without_a_level_is_not_active() {
        let mut d = device();
        d.apply(BatteryReading::fresh(None, None), 1);
        assert_eq!((d.status, d.level), (Status::Unavailable, None));
    }
}
