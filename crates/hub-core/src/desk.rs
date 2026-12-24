//! Where the devices are, the effect that crosses all of them, and saved light choices.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{DeviceKind, DeviceState, Direction, Lighting};

/// The top left corner of a device, on a desk of `Desk::WIDTH` by `Desk::HEIGHT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub shared: Option<Lighting>,
    /// Choices of the single devices, by id.
    pub own: BTreeMap<String, Lighting>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    /// One effect for all devices. Their own choices wait until it is `None` again.
    pub shared: Option<Lighting>,
    /// By device id. Only of those that the user moved.
    pub places: BTreeMap<String, Place>,
    pub profiles: Vec<Profile>,
}

/// The way of an effect across the desk, seen from one device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Path {
    direction: Direction,
    /// Left, top, width and height.
    device: [f64; 4],
    all: [f64; 4],
}

impl Path {
    /// The position from 0 to 1 for `frame`, of a point given in fractions of the device.
    pub fn at(&self, x: f64, y: f64) -> f64 {
        let along = |axis: usize, point: f64| {
            let point = self.device[axis] + point * self.device[axis + 2];
            (point - self.all[axis]) / self.all[axis + 2]
        };
        match self.direction {
            Direction::Right => along(0, x),
            Direction::Left => 1.0 - along(0, x),
            Direction::Down => along(1, y),
            Direction::Up => 1.0 - along(1, y),
        }
    }
}

impl Desk {
    pub const WIDTH: u16 = 1000;
    pub const HEIGHT: u16 = 440;
    pub const MAX_PROFILES: usize = 20;
    /// In characters.
    pub const MAX_NAME: usize = 40;

    /// Width and height of a device.
    pub fn size(kind: DeviceKind) -> (u16, u16) {
        match kind {
            DeviceKind::Mouse => (70, 128),
            DeviceKind::Keyboard => (324, 136),
            DeviceKind::Headset => (174, 184),
            DeviceKind::Gamepad => (164, 112),
            DeviceKind::Lighting => (204, 204),
            DeviceKind::Memory => (160, 100),
            DeviceKind::Graphics => (230, 110),
            DeviceKind::Cooler => (152, 152),
            DeviceKind::Strip => (244, 64),
            DeviceKind::Microphone => (104, 184),
            DeviceKind::Display => (224, 164),
            _ => (80, 80),
        }
    }

    /// The nearest place where the whole device is on the desk.
    pub fn fit(place: Place, kind: DeviceKind) -> Place {
        let (width, height) = Self::size(kind);
        Place { x: place.x.min(Self::WIDTH - width), y: place.y.min(Self::HEIGHT - height) }
    }

    /// The devices with lights, where the user put them or where they usually are.
    pub fn arrange<'a>(&self, devices: &'a [DeviceState]) -> Vec<(&'a DeviceState, Place)> {
        self.arrange_if(devices, |d| d.lights.is_some())
    }

    fn arrange_if<'a>(
        &self,
        devices: &'a [DeviceState],
        shown: impl Fn(&DeviceState) -> bool,
    ) -> Vec<(&'a DeviceState, Place)> {
        let mut arranged: Vec<(&DeviceState, Place)> = Vec::new();
        for device in devices.iter().filter(|d| shown(d)) {
            let place = self.places.get(&device.id).copied().unwrap_or_else(|| {
                let (x, y): (u16, u16) = match device.kind {
                    DeviceKind::Mouse => (710, 288),
                    DeviceKind::Keyboard => (320, 280),
                    DeviceKind::Headset => (790, 20),
                    DeviceKind::Gamepad => (70, 290),
                    DeviceKind::Lighting => (40, 20),
                    DeviceKind::Memory => (290, 30),
                    DeviceKind::Graphics => (490, 30),
                    _ => (400, 60),
                };
                // Several of a kind do not hide each other.
                let same = arranged.iter().filter(|(d, _)| d.kind == device.kind).count() as u16;
                Place { x: x + 30 * same.min(9), y: y.saturating_sub(30 * same.min(9)) }
            });
            arranged.push((device, Self::fit(place, device.kind)));
        }
        arranged
    }

    /// `None` when there is no shared effect or no such device.
    pub fn path(&self, id: &str, devices: &[DeviceState]) -> Option<Path> {
        let direction = self.shared?.direction;
        // The lights of a device that was just found are not known everywhere yet.
        let arranged = self.arrange_if(devices, |d| d.lights.is_some() || d.id == id);
        let area = |(device, place): &(&DeviceState, Place)| {
            let (width, height) = Self::size(device.kind);
            [place.x, place.y, width, height].map(f64::from)
        };
        let found = arranged.iter().find(|(d, _)| d.id == id)?;
        let device = area(found);
        if found.0.lights.as_ref().is_some_and(|l| l.onboard) {
            // It runs the effect itself, so the whole effect fits in it.
            return Some(Path { direction, device, all: device });
        }
        let [mut left, mut top, mut right, mut bottom] = [f64::MAX, f64::MAX, 0.0, 0.0];
        for [x, y, w, h] in arranged.iter().map(area) {
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + w), bottom.max(y + h));
        }
        Some(Path { direction, device, all: [left, top, right - left, bottom - top] })
    }

    /// Whether the lights are as this profile has them.
    pub fn uses(&self, profile: &Profile, devices: &[DeviceState]) -> bool {
        let chosen = |id: &String| {
            let device = devices.iter().find(|d| d.id == *id);
            device.and_then(|d| d.lights.as_ref()).map(|l| l.lighting)
        };
        self.shared == profile.shared
            && (self.shared.is_some()
                || profile.own.iter().all(|(id, own)| chosen(id).is_none_or(|l| l == Some(*own))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlertRule, LightStatus, Lights, Link, Status, Supported};

    fn device(id: &str, kind: DeviceKind) -> DeviceState {
        DeviceState {
            id: id.into(),
            name: id.into(),
            kind,
            link: Link::Usb,
            status: Status::PluggedIn,
            level: None,
            coarse: false,
            alert: AlertRule::default(),
            borrowed: None,
            power: Default::default(),
            lights: Some(Lights {
                effects: Supported::software(),
                onboard: false,
                zones: Vec::new(),
                lighting: None,
                status: LightStatus::Idle,
            }),
        }
    }

    fn desk(direction: Direction) -> Desk {
        Desk { shared: Some(Lighting { direction, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn an_effect_crosses_the_devices_in_the_order_of_the_desk() {
        let devices = [device("keys", DeviceKind::Keyboard), device("pad", DeviceKind::Gamepad)];
        let middle = |desk: &Desk, id| desk.path(id, &devices).unwrap().at(0.5, 0.5);
        let mut right = desk(Direction::Right);
        assert!(middle(&right, "pad") < middle(&right, "keys"));
        assert_eq!(right.path("pad", &devices).unwrap().at(0.0, 0.0), 0.0);
        assert_eq!(right.path("keys", &devices).unwrap().at(1.0, 0.0), 1.0);
        let left = desk(Direction::Left);
        assert!(middle(&left, "pad") > middle(&left, "keys"));

        right.places.insert("pad".into(), Place { x: 900, y: 0 });
        assert!(middle(&right, "pad") > middle(&right, "keys"), "it was moved");
        let mut alone = devices.clone();
        alone[1].lights.as_mut().unwrap().onboard = true;
        let path = right.path("pad", &alone).unwrap();
        assert_eq!((path.at(0.0, 0.5), path.at(1.0, 0.5)), (0.0, 1.0), "it does not see the desk");
        right.shared = None;
        assert_eq!(right.path("pad", &devices), None);
    }

    #[test]
    fn devices_stay_on_the_desk_and_do_not_hide_each_other() {
        let kinds = [
            DeviceKind::Mouse,
            DeviceKind::Keyboard,
            DeviceKind::Headset,
            DeviceKind::Gamepad,
            DeviceKind::Microphone,
            DeviceKind::Lighting,
        ];
        let mut devices: Vec<_> = kinds.iter().map(|k| device(&format!("{k:?}"), *k)).collect();
        devices.extend((0..12).map(|i| device(&i.to_string(), DeviceKind::Lighting)));
        devices.push(DeviceState { lights: None, ..device("dark", DeviceKind::Mouse) });
        let mut desk = Desk::default();
        desk.places.insert("Mouse".into(), Place { x: u16::MAX, y: u16::MAX });
        let arranged = desk.arrange(&devices);
        assert_eq!(arranged.len(), 18, "only those with lights");
        for (device, place) in &arranged {
            let (width, height) = Desk::size(device.kind);
            assert!(place.x + width <= Desk::WIDTH && place.y + height <= Desk::HEIGHT);
        }
        assert_ne!(arranged[5].1, arranged[6].1);
    }

    #[test]
    fn a_profile_is_in_use_until_a_choice_differs() {
        let (own, off) = (Lighting::default(), Lighting { brightness: 5, ..Default::default() });
        let mut devices = [device("a", DeviceKind::Mouse)];
        let profile = Profile {
            name: "Work".into(),
            shared: None,
            own: [("a".into(), own), ("gone".into(), own)].into(),
        };
        let mut desk = Desk::default();
        assert!(!desk.uses(&profile, &devices));
        devices[0].lights.as_mut().unwrap().lighting = Some(own);
        assert!(desk.uses(&profile, &devices), "an absent device does not count");
        devices[0].lights.as_mut().unwrap().lighting = Some(off);
        assert!(!desk.uses(&profile, &devices));
        desk.shared = Some(off);
        assert!(desk.uses(&Profile { shared: Some(off), ..profile }, &devices));
    }
}
