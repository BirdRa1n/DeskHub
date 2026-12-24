//! What the window says about a device. An old level is always presented with its time.

use gpui::SharedString;
use hub_core::{
    BorrowedState, Design, Desk, DeviceKind, DeviceState, Direction, Effect, Fan, FanFault,
    FanMode, FanReport, FanRule, FanState, HelperState, LightStatus, Lighting, Lights, Link,
    Palette, Profile, Sensor, Snapshot, Status, Update, UpdateStep, branding::APP_NAME, duration,
};
use jiff::{Timestamp, Zoned};

use crate::guide::Step;

pub const NO_DEVICES: &str =
    "Plug in the receiver, turn on Bluetooth or use the cable. The list updates by itself.";

/// Short state for lists, such as "Sleeping, seen at 12:20".
pub fn summary(device: &DeviceState, now: &Zoned) -> String {
    let title = title(device);
    match (device.status, seen(device, now)) {
        (Status::Active | Status::PluggedIn, seen) if device.is_charging() => {
            let mut text = title.to_owned();
            if let Some(since) = device.power.charging_since.filter(|_| !device.is_charged()) {
                text += &format!(" for {}", duration(unix(now).saturating_sub(since)));
            }
            match (full_in(device, now), seen) {
                (Some(left), _) => text += &format!(", full in about {left}"),
                (None, Some(seen)) if device.status == Status::PluggedIn => {
                    text += &format!(", level read {seen}");
                }
                _ => {}
            }
            text
        }
        (Status::Active, _) => match device.power.use_left {
            Some(left) => format!("{title}, about {} left", duration(left)),
            None => format!("{title}, {}", link(device.link)),
        },
        (
            Status::Asleep | Status::Disconnected | Status::NoReading | Status::Unavailable,
            Some(seen),
        ) => {
            format!("{title}, seen {seen}")
        }
        _ => title.into(),
    }
}

/// The state for the tray panel, where the level stands beside it.
pub fn brief(device: &DeviceState, now: &Zoned) -> String {
    let left = device.power.use_left.filter(|_| device.status == Status::Active);
    match (full_in(device, now), left) {
        (Some(full), _) if device.is_charging() => format!("Full in {full}"),
        (_, Some(left)) if !device.is_charging() => format!("{} left", duration(left)),
        _ => summary(device, now),
    }
}

pub fn headline(snapshot: &Snapshot) -> String {
    match snapshot.devices.iter().filter(|d| d.is_low()).count() {
        0 => overview(snapshot).trim_end_matches('.').into(),
        1 => "One needs charging".into(),
        n => format!("{n} need charging"),
    }
}

/// What the lights show, by the name of the profile where there is one. `None` without lights.
pub fn lights_now(desk: &Desk, devices: &[DeviceState]) -> Option<String> {
    devices.iter().find(|d| d.lights.is_some())?;
    let profile = desk.profiles.iter().find(|p| desk.uses(p, devices));
    Some(match (profile, desk.shared) {
        (Some(profile), _) => profile.name.clone(),
        (None, Some(shared)) => effect(shared.effect).into(),
        (None, None) => "Each its own".into(),
    })
}

/// The first temperature, and who decides the speeds.
pub fn fans_now(report: &FanReport, rules: &[FanRule]) -> String {
    if report.fans.iter().any(|f| f.state == FanState::TooHot) {
        return "Too hot".into();
    }
    let mode = |fan: &Fan| match rules.iter().find(|r| r.id == fan.id).map(|r| &r.mode) {
        None | Some(FanMode::Auto) => "automatic",
        Some(FanMode::Fixed(_)) => "fixed",
        Some(FanMode::Curve { .. }) => "curve",
    };
    let mut modes = report.fans.iter().map(mode);
    let Some(first) = modes.next() else { return "No fans found".into() };
    let mode = if modes.all(|mode| mode == first) { first } else { "mixed" };
    match report.sensors.iter().find_map(|s| s.celsius) {
        Some(celsius) => format!("{celsius} °C, {mode}"),
        None => mode[..1].to_uppercase() + &mode[1..],
    }
}

fn unix(now: &Zoned) -> u64 {
    now.timestamp().as_second().max(0) as u64
}

/// `None` also when that time has passed.
fn full_in(device: &DeviceState, now: &Zoned) -> Option<String> {
    let left = device.power.full_at?.checked_sub(unix(now)).filter(|left| *left >= 60)?;
    Some(duration(left))
}

/// What is known about the time that the battery lasts: name, value and explanation.
pub fn battery_life(device: &DeviceState) -> (&'static str, String, String) {
    let about = |time| format!("About {}", duration(time));
    let full =
        |time| format!("A full battery lasts about {}, going by how you use it.", duration(time));
    match (device.power.use_left, device.power.full_use) {
        (Some(left), Some(all)) => ("Use left", about(left), full(all)),
        (None, Some(all)) => {
            ("A full battery lasts", about(all), "Going by how you use it.".into())
        }
        _ => {
            let part = if device.coarse { 20 } else { 10 };
            let hint = format!("Shown after an hour of use and {part}% of the battery.");
            ("Use left", "Learning".into(), hint)
        }
    }
}

/// The running charge, or the last one: name, value and explanation.
pub fn charge(device: &DeviceState, now: &Zoned) -> Option<(&'static str, String, String)> {
    if let Some(since) = device.power.charging_since {
        let hint = match full_in(device, now) {
            _ if device.is_charged() => "Fully charged. You can unplug it.".into(),
            Some(left) => format!("Full in about {left}, going by earlier charges."),
            None => format!("Since {}", moment(since, now)?),
        };
        return Some(("On the charger", duration(unix(now).saturating_sub(since)), hint));
    }
    let last = device.power.last_charge?;
    let levels = match (last.before, last.after) {
        (Some(before), Some(after)) => format!(", from {before}% to {after}%"),
        (Some(before), None) => format!(", from {before}%"),
        (None, Some(after)) => format!(", up to {after}%"),
        (None, None) => String::new(),
    };
    let hint = format!("Ended {}{levels}", moment(last.to, now)?);
    Some(("Last charge", duration(last.seconds()), hint))
}

/// Why nothing can be done with it.
pub fn why_unknown(device: &DeviceState) -> &'static str {
    match device.status {
        Status::InUseElsewhere => "In use by another app",
        Status::Unsupported => "Its battery cannot be read yet",
        _ => "No battery or lights found",
    }
}

pub fn title(device: &DeviceState) -> &'static str {
    match device.status {
        Status::Checking => "Checking the battery",
        _ if device.is_charged() => "Fully charged",
        _ if device.is_charging() => "Charging",
        Status::Active if device.is_low() => "Low battery",
        Status::Active => "In use",
        Status::Asleep => "Sleeping",
        Status::Disconnected => "Disconnected",
        Status::Unavailable => "Level not available",
        Status::NoReading => "No reading",
        Status::InUseElsewhere => "In use by another app",
        Status::Unsupported => "Battery not supported yet",
        Status::PluggedIn if device.link == Link::Inside => "Inside the computer",
        Status::PluggedIn => "Plugged in",
    }
}

/// What to do about a device that needs the user.
pub fn attention(device: &DeviceState) -> Option<String> {
    match () {
        () if device.is_low() => Some(format!("Charge the {}", device.name)),
        () if device.needs_attention() => Some(format!("{} does not answer", device.name)),
        () => None,
    }
}

/// What it means and what to do, for the page of the device.
pub fn advice(device: &DeviceState) -> Option<&'static str> {
    Some(match device.status {
        Status::Active if device.is_low() => "Plug in the cable to keep going.",
        Status::PluggedIn if device.level.is_some() => {
            "It does not share the level while on its cable. The level shown is from before."
        }
        Status::Asleep => "Updates when you use the device.",
        Status::Disconnected => "Turn the device on to reconnect.",
        Status::Unavailable if device.kind == DeviceKind::Gamepad => {
            "Over Bluetooth, this controller shares its level only while Steam or a game uses it."
        }
        Status::Unavailable => "The device answers, but does not share its level.",
        Status::NoReading => "The device did not answer after several tries.",
        Status::InUseElsewhere => {
            "Another program is controlling it. Close that program to use it here."
        }
        Status::Unsupported => "The device was found, but its battery cannot be read yet.",
        _ => return None,
    })
}

/// The title of a step of the guide, and what it is about.
pub fn guide(step: Step) -> (String, &'static str) {
    match step {
        Step::Devices => (
            format!("Welcome to {APP_NAME}"),
            "The batteries, lights and fans of your devices, in one place.",
        ),
        Step::Look => ("Choose a look".into(), "The window changes along with your choice."),
        Step::Everyday => (
            "Every day".into(),
            "What happens on its own. You can change all of this in the settings.",
        ),
    }
}

/// How many devices the guide shows, and what comes next.
pub fn found(count: usize, scanning: bool) -> (String, &'static str) {
    match (count, scanning) {
        (0, true) => ("Looking for devices".into(), NO_DEVICES),
        (0, false) => ("No devices found yet".into(), NO_DEVICES),
        (1, _) => ("1 device found".into(), "Others appear by themselves when you connect them."),
        (n, _) => {
            (format!("{n} devices found"), "Others appear by themselves when you connect them.")
        }
    }
}

pub fn palette(palette: Palette) -> &'static str {
    match palette {
        Palette::Graphite => "Graphite",
        Palette::Cobalt => "Cobalt",
        Palette::Plum => "Plum",
        Palette::Moss => "Moss",
    }
}

pub fn design(design: Design) -> (&'static str, &'static str) {
    match design {
        Design::Panel => ("Panel", "Every device in one list, with a sidebar"),
        Design::Stage => ("Stage", "One device at a time, filling the window"),
    }
}

pub fn effect(effect: Effect) -> &'static str {
    match effect {
        Effect::Static => "Static",
        Effect::Gradient => "Gradient",
        Effect::Battery => "Battery level",
        Effect::Breathing => "Breathe",
        Effect::Wave => "Wave",
        Effect::Rainbow => "Rainbow",
        Effect::Sparkle => "Sparkle",
        Effect::Off => "Off",
    }
}

/// What the current effect asks of this computer.
pub fn lighting_cost(lights: &Lights, lighting: Option<Lighting>) -> &'static str {
    match lighting {
        None => "Choose one to control the lights. Until then they stay as they are.",
        Some(_) if lights.onboard => "The device runs it alone. The preview is approximate.",
        Some(l) if l.effect.is_animated() => "Animated. Up to 20 updates per second are sent.",
        Some(_) => "Still. Sent once, then nothing runs.",
    }
}

pub fn direction(direction: Direction) -> &'static str {
    match direction {
        Direction::Right => "Right",
        Direction::Left => "Left",
        Direction::Down => "Down",
        Direction::Up => "Up",
    }
}

/// How the devices show the effect of the desk, where they cannot show it as it is.
pub fn shared_effect<'a>(
    shared: Lighting,
    devices: impl Iterator<Item = &'a DeviceState>,
) -> SharedString {
    let mut notes = Vec::new();
    let mut alone = false;
    for device in devices {
        let Some(lights) = &device.lights else { continue };
        let shown = lights.nearest(shared).effect;
        alone |= lights.onboard && shown.is_animated();
        if shown != shared.effect {
            notes.push(format!("{} shows {} instead.", device.name, effect(shown)));
        } else if matches!(shown, Effect::Wave | Effect::Breathing | Effect::Sparkle)
            && lights.supported(shown).is_some_and(|s| !s.color)
        {
            notes.push(format!("{} uses its own colors.", device.name));
        }
    }
    if alone {
        notes.push("Some devices run it alone, so they do not move in step.".into());
    }
    if notes.is_empty() {
        notes.push("The same on every device.".into());
    }
    notes.join(" ").into()
}

pub fn profile(profile: &Profile) -> String {
    match (profile.shared, profile.own.len()) {
        (Some(l), _) => format!("{} on all devices", effect(l.effect)),
        (None, 0) => "Leaves the lights as they are".into(),
        (None, 1) => "Lights of 1 device".into(),
        (None, n) => format!("Lights of {n} devices"),
    }
}

/// Why the lights may not show the choice: title and what to do.
pub fn lighting_advice(device: &DeviceState, lights: &Lights) -> Option<(&'static str, String)> {
    Some(match &lights.status {
        LightStatus::InUse(program) => (
            "Lighting unavailable, in another app",
            format!("{program} is open and controls these lights. Close it and try again."),
        ),
        LightStatus::Failed(_) => {
            ("The lights did not change", "The device did not accept the change.".into())
        }
        _ if matches!(device.status, Status::Disconnected | Status::Asleep) => {
            (title(device), "The lights change when the device is on.".into())
        }
        _ => return None,
    })
}

/// Written to follow a comma.
pub fn link(link: Link) -> &'static str {
    match link {
        Link::Receiver => "wireless receiver",
        Link::Usb => "USB",
        Link::Bluetooth => "Bluetooth",
        Link::Inside => "inside the computer",
        Link::Unknown => "connected",
    }
}

pub fn kind(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "Mouse",
        DeviceKind::Keyboard => "Keyboard",
        DeviceKind::Headset => "Headset",
        DeviceKind::Gamepad => "Controller",
        DeviceKind::Microphone => "Microphone",
        DeviceKind::Lighting => "Lighting",
        DeviceKind::Display => "Display",
        DeviceKind::Memory => "Memory",
        DeviceKind::Graphics => "Graphics card",
        DeviceKind::Other => "Device",
    }
}

/// What the lights inside the computer need or do. `None` where there is no helper.
pub fn helper(snapshot: &Snapshot) -> Option<String> {
    let found: Vec<_> =
        snapshot.devices.iter().filter(|d| d.link == Link::Inside).map(|d| &*d.name).collect();
    Some(match &snapshot.helper {
        HelperState::Unavailable => return None,
        HelperState::Off => "Needs a small service, which runs only while it is used. Windows \
                             asks for your permission once."
            .into(),
        HelperState::Looking => "Looking for lights.".into(),
        HelperState::On { pawnio } => {
            let mut text = match found.is_empty() {
                true => "No lights that can be used here were found.".into(),
                false => format!("Found: {}.", found.join(", ")),
            };
            if !pawnio {
                text += " Memory and some motherboards need the PawnIO driver too, from pawnio.eu.";
            }
            text
        }
        HelperState::InUse(program) => {
            format!("{program} is open and controls these lights. Close it to use them here.")
        }
        HelperState::Outdated => "The service is of another version and must be updated.".into(),
        HelperState::Failed(_) => "The service does not answer.".into(),
    })
}

pub fn borrowed(state: &BorrowedState) -> String {
    match state {
        BorrowedState::Off => "OpenRGB knows this device. Its controllers were not tested with \
                               this app, so leave this off if you want no risk."
            .into(),
        BorrowedState::Looking => "Opening the device. This can take some seconds.".into(),
        BorrowedState::On => "Not tested with this app. Turn it off if anything is odd.".into(),
        BorrowedState::Silent => "The device does not answer yet. Is it awake?".into(),
        BorrowedState::InUse(program) => {
            format!("{program} is open and controls these lights. Close it to use them here.")
        }
        BorrowedState::Failed(_) => "The controllers of OpenRGB stopped.".into(),
    }
}

/// Why there are no fans to show, and what to do. `None` when they can be shown.
pub fn no_fans(helper: &HelperState) -> Option<(&'static str, String)> {
    Some(match helper {
        HelperState::On { .. } => return None,
        HelperState::Unavailable => {
            ("Fans cannot be used here", "There is no service for this system yet.".into())
        }
        HelperState::Off => (
            "Fans need a small service",
            "It runs only while it is used. Windows asks for your permission once.".into(),
        ),
        HelperState::Looking => ("Looking for fans", "This takes a few seconds.".into()),
        HelperState::InUse(program) => (
            "Another program is in use",
            format!("{program} is open and may control the same parts. Close it to use this page."),
        ),
        HelperState::Outdated => {
            ("The service must be updated", "It is of another version of this program.".into())
        }
        HelperState::Failed(_) => {
            ("The service does not answer", "The computer runs all fans meanwhile.".into())
        }
    })
}

pub fn fans(report: &FanReport) -> &'static str {
    let any = |state: fn(&FanState) -> bool| report.fans.iter().any(|f| state(&f.state));
    if any(|s| *s == FanState::TooHot) {
        "Too hot: the fans run at full speed."
    } else if any(|s| matches!(s, FanState::Fault(_))) {
        "A fan needs attention."
    } else if any(|s| *s == FanState::Controlled) {
        "Your choices are in use."
    } else if any(|s| *s == FanState::Auto) {
        "The computer runs all fans. Choose one to change it."
    } else {
        "The fans of this computer can only be read."
    }
}

/// What a fan does and why, and whether that is a problem.
pub fn fan(fan: &Fan, mode: &FanMode, sensors: &[Sensor]) -> (String, bool) {
    let text = match (fan.state, mode) {
        (FanState::ReadOnly, _) => "Can only be read on this computer".into(),
        (FanState::TooHot, _) => return ("Full speed, because it is too hot".into(), true),
        (FanState::Fault(fault), _) => {
            let why = match fault {
                FanFault::SensorLost => "a temperature cannot be read. It is tried again soon",
                FanFault::Stopped => "it stopped at that speed. Choose again to retry",
                FanFault::Changed => "another program changed it. Choose again to retry",
                FanFault::Refused => "it did not take the speed. Choose again to retry",
            };
            return (format!("Back to the computer: {why}"), true);
        }
        (FanState::Auto, FanMode::Auto) => "Automatic".into(),
        (FanState::Auto, _) => "Automatic, your choice follows in a moment".into(),
        (FanState::Controlled, FanMode::Auto) => "Returning to the computer".into(),
        (FanState::Controlled, FanMode::Fixed(percent)) => format!("Fixed at {percent}%"),
        (FanState::Controlled, FanMode::Curve { sensor, .. }) => {
            let name = sensors.iter().find(|s| s.id == *sensor).map_or("?", |s| &s.name);
            format!("Curve by {name}")
        }
    };
    (text, false)
}

/// What the helper does whatever the choice is.
pub fn fan_limits(fan: &Fan, sensors: &[Sensor]) -> String {
    let guard = sensors.iter().find(|s| s.id == fan.guard);
    let mut text = format!("Never slower than {}%.", fan.minimum);
    if let Some((name, limit)) = guard.and_then(|s| Some((&s.name, s.limit?))) {
        text += &format!(" Full speed from {limit} °C ({name}).");
    }
    if fan.guard == "cpu" {
        text += " Leave the pump of a water cooler on automatic.";
    }
    text
}

/// "at 12:20" today, "Dec 22, 23:05" before.
pub fn seen(device: &DeviceState, now: &Zoned) -> Option<String> {
    moment(device.level?.read_at, now)
}

fn moment(at: u64, now: &Zoned) -> Option<String> {
    let at = Timestamp::from_second(at.try_into().ok()?).ok()?;
    let at = at.to_zoned(now.time_zone().clone());
    let format = if at.date() == now.date() { "at %H:%M" } else { "%b %-d, %H:%M" };
    Some(at.strftime(format).to_string())
}

/// What is known about new versions: a title and a hint.
pub fn update(update: &Update, current: &str, now: &Zoned) -> (String, String) {
    let error = update.error.as_deref();
    match (update.step, &update.found) {
        (UpdateStep::Unavailable, _) => (
            "This copy does not update itself".into(),
            "Only an installed one does. Every version is on the page of the project.".into(),
        ),
        (UpdateStep::Checking, _) => ("Looking for a new version".into(), "One moment.".into()),
        (UpdateStep::Downloading(_), found) => {
            let hint = found.as_ref().map(|found| format!("{APP_NAME} {}", found.version));
            ("Downloading the new version".into(), hint.unwrap_or("One moment.".into()))
        }
        (UpdateStep::Installing, _) => (
            "Installing the new version".into(),
            "This window closes and comes back in a few seconds.".into(),
        ),
        (UpdateStep::Idle, Some(found)) => {
            let size = found.size as f64 / f64::from(1 << 20);
            let hint = format!("You have {current}. The download has {size:.1} MB.");
            let hint = error.map(|error| format!("{error} {hint}")).unwrap_or(hint);
            (format!("{APP_NAME} {} is available", found.version), hint)
        }
        (UpdateStep::Idle, None) => {
            let checked = update.checked_at.and_then(|at| moment(at, now));
            match (error, checked) {
                (Some(error), _) => ("The last search did not work".into(), error.into()),
                (None, Some(at)) => {
                    ("You have the newest version".into(), format!("{current}, checked {at}"))
                }
                (None, None) => (format!("You have version {current}"), "Not checked yet".into()),
            }
        }
    }
}

pub fn overview(snapshot: &Snapshot) -> String {
    let attention = snapshot.devices.iter().filter(|d| d.needs_attention()).count();
    match attention {
        0 if snapshot.scanning => "Checking your devices.".into(),
        0 if snapshot.devices.iter().any(|d| d.status == Status::Active) => "All good.".into(),
        0 => "No device needs attention.".into(),
        1 => "1 device needs attention.".into(),
        n => format!("{n} devices need attention."),
    }
}

#[cfg(test)]
mod tests {
    use hub_core::{BatteryReading, Outcome, Supported};

    use super::*;

    fn device() -> DeviceState {
        DeviceState {
            id: "x".into(),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            link: Link::Receiver,
            status: Status::Checking,
            level: None,
            coarse: false,
            alert: Default::default(),
            lights: None,
            borrowed: None,
            power: Default::default(),
        }
    }

    fn at(text: &str) -> Zoned {
        text.parse().unwrap()
    }

    #[test]
    fn what_needs_the_user_says_what_to_do() {
        let now = at("2026-12-23T14:20[UTC]").timestamp().as_second() as u64;
        let mut d = device();
        assert_eq!(attention(&d), None);
        d.apply(BatteryReading::fresh(Some(64), Some(false)), now);
        assert_eq!(attention(&d), None);
        d.apply(BatteryReading::fresh(Some(9), Some(false)), now);
        assert_eq!(attention(&d).as_deref(), Some("Charge the Mouse"));
        d.status = Status::NoReading;
        assert_eq!(attention(&d).as_deref(), Some("Mouse does not answer"));
    }

    #[test]
    fn the_tray_panel_is_brief() {
        let now = at("2026-12-23T14:20[UTC]");
        let unix = now.timestamp().as_second() as u64;
        let mut d = device();
        d.apply(BatteryReading::fresh(Some(64), Some(false)), unix);
        assert_eq!(brief(&d, &now), "In use, wireless receiver");
        d.power.use_left = Some(38 * 3600);
        assert_eq!(brief(&d, &now), "38 h left");
        d.apply(BatteryReading::fresh(Some(64), Some(true)), unix);
        assert_eq!(brief(&d, &now), "Charging", "the time of use says nothing now");
        d.power.full_at = Some(unix + 4200);
        assert_eq!(brief(&d, &now), "Full in 1 h 10 min");
        d.status = Status::Asleep;
        assert_eq!(brief(&d, &now), "Sleeping, seen at 14:20");

        let mut low = device();
        low.apply(BatteryReading::fresh(Some(9), Some(false)), unix);
        let headline = |devices: &[&DeviceState]| {
            let devices = devices.iter().map(|d| (*d).clone()).collect();
            super::headline(&Snapshot { devices, ..Default::default() })
        };
        assert_eq!(headline(&[&low, &d]), "One needs charging");
        assert_eq!(headline(&[&low, &low]), "2 need charging");
        assert_eq!(headline(&[&d]), "No device needs attention");
    }

    #[test]
    fn the_tray_panel_names_the_lights() {
        let lighting = |effect| Lighting { effect, ..Default::default() };
        let mut d = device();
        let mut desk = Desk::default();
        assert_eq!(lights_now(&desk, std::slice::from_ref(&d)), None, "nothing has lights");
        d.lights = Some(Lights {
            effects: Vec::new(),
            onboard: false,
            zones: Vec::new(),
            lighting: Some(lighting(Effect::Static)),
            status: LightStatus::Applied,
        });
        let devices = [d];
        assert_eq!(lights_now(&desk, &devices).as_deref(), Some("Each its own"));
        desk.shared = Some(lighting(Effect::Wave));
        assert_eq!(lights_now(&desk, &devices).as_deref(), Some("Wave"));
        let (name, shared) = ("Evening".into(), desk.shared);
        desk.profiles.push(Profile { name, shared, own: Default::default() });
        assert_eq!(lights_now(&desk, &devices).as_deref(), Some("Evening"));
    }

    #[test]
    fn the_tray_panel_sums_up_the_fans() {
        let fan = |id: &str, state| Fan {
            id: id.into(),
            name: id.into(),
            rpm: Some(900),
            percent: Some(50),
            minimum: 30,
            guard: "cpu".into(),
            state,
        };
        let rule = |id: &str, mode| FanRule { id: id.into(), mode };
        let sensor = |celsius| Sensor {
            id: "cpu".into(),
            name: "Processor".into(),
            celsius,
            limit: Some(90),
        };
        let mut report = FanReport::default();
        assert_eq!(fans_now(&report, &[]), "No fans found");
        report.fans = vec![fan("a", FanState::Auto), fan("b", FanState::Auto)];
        report.sensors = vec![sensor(Some(54))];
        assert_eq!(fans_now(&report, &[]), "54 °C, automatic");
        let curve = rule("a", FanMode::curve("cpu"));
        assert_eq!(fans_now(&report, std::slice::from_ref(&curve)), "54 °C, mixed");
        assert_eq!(fans_now(&report, &[curve, rule("b", FanMode::curve("cpu"))]), "54 °C, curve");
        report.sensors = vec![sensor(None)];
        assert_eq!(fans_now(&report, &[]), "Automatic");
        report.fans[1].state = FanState::TooHot;
        assert_eq!(fans_now(&report, &[]), "Too hot");
    }

    #[test]
    fn an_old_level_always_carries_its_time() {
        let now = at("2026-12-23T14:20[UTC]");
        let mut d = device();
        assert_eq!(summary(&d, &now), "Checking the battery");
        let read = at("2026-12-23T12:20[UTC]").timestamp().as_second() as u64;
        d.apply(BatteryReading::fresh(Some(64), Some(false)), read);
        assert_eq!(summary(&d, &now), "In use, wireless receiver");
        d.apply(BatteryReading::missing(Outcome::Asleep), read + 60);
        assert_eq!(summary(&d, &now), "Sleeping, seen at 12:20");
        d.apply(BatteryReading::missing(Outcome::Offline), read + 60);
        d.status = Status::PluggedIn;
        assert_eq!(summary(&d, &now), "Charging, level read at 12:20");
        d.power.charging_since = Some(read + 60);
        let later = at("2026-12-23T13:21[UTC]");
        assert_eq!(summary(&d, &later), "Charging for 1 h, level read at 12:20");
        d.power.full_at = Some(read + 5460);
        assert_eq!(summary(&d, &later), "Charging for 1 h, full in about 30 min");
        assert_eq!(charge(&d, &later).unwrap().1, "1 h");
        d.status = Status::Disconnected;
        assert_eq!(summary(&d, &at("2026-12-24T09:00[UTC]")), "Disconnected, seen Dec 23, 12:20");
    }

    #[test]
    fn says_where_the_shared_effect_looks_different() {
        let mut board = device();
        board.name = "Board".into();
        let plain = |effect| Supported { effect, color: false, brightness: false, speed: true };
        board.lights = Some(Lights {
            effects: [Effect::Static, Effect::Breathing, Effect::Wave].map(plain).into(),
            onboard: true,
            zones: Vec::new(),
            lighting: None,
            status: LightStatus::Idle,
        });
        let say =
            |effect| shared_effect(Lighting { effect, ..Default::default() }, [&board].into_iter());
        let alone = "Some devices run it alone, so they do not move in step.";
        assert_eq!(say(Effect::Sparkle), format!("Board shows Breathe instead. {alone}"));
        assert_eq!(say(Effect::Wave), format!("Board uses its own colors. {alone}"));
        assert_eq!(say(Effect::Static), "The same on every device.");
    }

    #[test]
    fn only_a_search_that_worked_says_newest() {
        let now = at("2026-12-23T14:20[UTC]");
        let mut u = Update { step: UpdateStep::Idle, ..Default::default() };
        assert_eq!(update(&u, "0.1.0", &now).0, "You have version 0.1.0");
        u.checked_at = Some(unix(&now));
        let newest = ("You have the newest version".into(), "0.1.0, checked at 14:20".into());
        assert_eq!(update(&u, "0.1.0", &now), newest);
        u.error = Some("No connection.".into());
        assert_eq!(update(&u, "0.1.0", &now).1, "No connection.");
        let (version, notes) = ("0.2.0".into(), String::new());
        u.found = Some(hub_core::NewVersion { version, size: 7 << 20, notes });
        let (title, hint) = update(&u, "0.1.0", &now);
        assert_eq!(title, "DeskHub 0.2.0 is available");
        assert_eq!(hint, "No connection. You have 0.1.0. The download has 7.0 MB.");
        u.step = UpdateStep::Downloading(40);
        assert_eq!(update(&u, "0.1.0", &now).1, "DeskHub 0.2.0");
    }

    #[test]
    fn overview_does_not_claim_all_good_without_a_reading() {
        let mut snapshot = Snapshot { devices: vec![device()], ..Default::default() };
        assert_eq!(overview(&snapshot), "No device needs attention.");
        snapshot.devices[0].apply(BatteryReading::fresh(Some(80), None), 1);
        assert_eq!(overview(&snapshot), "All good.");
        snapshot.devices[0].apply(BatteryReading::fresh(Some(9), None), 1);
        assert_eq!(overview(&snapshot), "1 device needs attention.");
    }

    #[test]
    fn says_that_motherboards_need_the_driver_too() {
        let mut snapshot =
            Snapshot { helper: HelperState::On { pawnio: false }, ..Default::default() };
        let text = helper(&snapshot).unwrap();
        assert!(text.contains("motherboards need the PawnIO driver"), "{text}");
        snapshot.helper = HelperState::On { pawnio: true };
        assert!(!helper(&snapshot).unwrap().contains("PawnIO"));
    }

    #[test]
    fn says_what_a_fan_does_and_what_is_wrong() {
        let mut fan = Fan {
            id: "a".into(),
            name: "A".into(),
            rpm: Some(900),
            percent: Some(50),
            minimum: 30,
            guard: "cpu".into(),
            state: FanState::Controlled,
        };
        let name = "Processor".into();
        let sensors = [Sensor { id: "cpu".into(), name, celsius: Some(50), limit: Some(90) }];
        let curve = FanMode::curve("cpu");
        assert_eq!(super::fan(&fan, &curve, &sensors), ("Curve by Processor".into(), false));
        assert!(fan_limits(&fan, &sensors).contains("from 90 °C (Processor)"));
        for fault in [FanFault::SensorLost, FanFault::Stopped, FanFault::Changed, FanFault::Refused]
        {
            fan.state = FanState::Fault(fault);
            let (text, alert) = super::fan(&fan, &curve, &sensors);
            assert!(alert && text.starts_with("Back to the computer: "), "{text}");
        }
        let report = FanReport { fans: vec![fan], ..Default::default() };
        assert_eq!(fans(&report), "A fan needs attention.");
        assert!(no_fans(&HelperState::On { pawnio: true }).is_none());
    }
}
