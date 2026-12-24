use std::collections::BTreeMap;
use std::ffi::{CStr, c_char};
use std::fs::File;
use std::io;
use std::os::windows::io::AsHandle;
use std::sync::mpsc;
use std::thread;

use anyhow::{Context, Result, bail, ensure};
// Only for its C library.
use hidapi as _;
use hub_core::{DeviceKind, Effect, Lighting, Part, Rgb, Supported, Zone};
use hub_ipc::usb::{Request, Response, part_id};
use serde::Deserialize;

use crate::modes::{self, Look, Mode};
use crate::packed;

unsafe extern "C" {
    fn usb_mute();
    fn usb_exit() -> !;
    fn usb_detect(products: *const u32, count: usize) -> bool;
    fn usb_describe() -> *const c_char;
    fn usb_apply(
        controller: usize,
        mode: usize,
        look: *const Look,
        colors: *const u32,
        count: usize,
        color: u32,
    ) -> bool;
    fn usb_show(controller: usize, mode: usize, colors: *const u32, count: usize) -> bool;
}

#[derive(Debug, Clone, Deserialize)]
struct Controller {
    /// Vendor in the upper half, product in the lower one.
    product: u32,
    name: String,
    kind: i32,
    zones: Vec<Zone>,
    modes: Vec<Mode>,
}

impl Controller {
    fn leds(&self) -> usize {
        self.zones.iter().map(|z| usize::from(z.leds)).sum()
    }
}

/// Until the agent closes the input or ends.
pub fn serve() -> Result<()> {
    let mut output = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    // SAFETY: takes nothing. The answers use their own handle.
    unsafe { usb_mute() };
    let mut devices = Devices::default();
    let (sender, requests) = mpsc::channel();
    // On its own thread, so that the end of the agent ends a controller that hangs, too.
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(request) = hub_ipc::receive(&mut input) {
            let _ = sender.send(request);
        }
        // SAFETY: nothing is left to do.
        unsafe { usb_exit() }
    });
    while let Ok(request) = requests.recv() {
        let response =
            devices.answer(request).unwrap_or_else(|error| Response::Error(format!("{error:#}")));
        if hub_ipc::send(&mut output, &response).is_err() {
            break;
        }
    }
    // SAFETY: nothing is left to do.
    unsafe { usb_exit() }
}

#[derive(Default)]
struct Devices {
    searched: bool,
    controllers: Vec<Controller>,
    parts: Vec<(Part, Vec<usize>)>,
}

impl Devices {
    fn answer(&mut self, request: Request) -> Result<Response> {
        match request {
            Request::Find { products } => {
                ensure!(!self.searched, "it already searched");
                self.searched = true;
                let products: Vec<_> = products
                    .iter()
                    .map(|&(vid, pid)| u32::from(vid) << 16 | u32::from(pid))
                    .collect();
                // SAFETY: called once, and the products live during the call.
                ensure!(unsafe { usb_detect(products.as_ptr(), products.len()) }, "HID failed");
                self.describe()
            }
            Request::Parts => self.describe(),
            Request::Apply { id, lighting } => self.apply(&id, &lighting),
            Request::Show { id, colors } => self.show(&id, &colors),
        }
    }

    fn describe(&mut self) -> Result<Response> {
        // SAFETY: the text ends in zero and stays until the next call.
        let text = unsafe { CStr::from_ptr(usb_describe()) };
        self.controllers = serde_json::from_slice(text.to_bytes())?;
        self.parts = group(&self.controllers);
        let parts = self.parts.iter().map(|(part, _)| part.clone()).collect();
        Ok(Response::Parts { parts, pawnio: false })
    }

    fn members(&self, id: &str) -> Result<&[usize]> {
        let part = self.parts.iter().find(|(part, _)| part.id == id);
        Ok(&part.context("this device was not found")?.1)
    }

    fn apply(&self, id: &str, lighting: &Lighting) -> Result<Response> {
        for &at in self.members(id)? {
            let command = modes::command(&self.controllers[at].modes, lighting)
                .context("it does not have this effect")?;
            // SAFETY: the pointers live during the call. The bridge checks the indices.
            let done = unsafe {
                usb_apply(
                    at,
                    command.mode,
                    &command.look,
                    command.colors.as_ptr(),
                    command.colors.len(),
                    command.color,
                )
            };
            ensure!(done, "the lights could not be changed");
        }
        Ok(Response::Ok)
    }

    fn show(&self, id: &str, colors: &[Rgb]) -> Result<Response> {
        let colors: Vec<_> = colors.iter().map(|&color| packed(color)).collect();
        for &at in self.members(id)? {
            let controller = &self.controllers[at];
            let Some(mode) = modes::direct(&controller.modes) else {
                bail!("it does not take single colors");
            };
            ensure!(colors.len() >= controller.leds(), "a color is missing");
            // SAFETY: the colors live during the call. The bridge checks the indices.
            let done = unsafe { usb_show(at, mode, colors.as_ptr(), colors.len()) };
            ensure!(done, "the lights could not be changed");
        }
        Ok(Response::Ok)
    }
}

/// One part for each product. Its controllers, and equal devices, are lit together.
fn group(controllers: &[Controller]) -> Vec<(Part, Vec<usize>)> {
    let mut products: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (at, controller) in controllers.iter().enumerate().filter(|(_, c)| c.leds() > 0) {
        products.entry(controller.product).or_default().push(at);
    }
    let part = |(product, members): (u32, Vec<usize>)| {
        let all = || members.iter().map(|&at| &controllers[at]);
        // The first with the most LEDs says what it is.
        let main = all().rev().max_by_key(|c| c.leds())?;
        let streams = all().all(|c| modes::direct(&c.modes).is_some());
        let effects: Vec<Supported> = match streams {
            // Which level would be shown is not known here.
            true => {
                Supported::software().into_iter().filter(|s| s.effect != Effect::Battery).collect()
            }
            false => Effect::ALL
                .into_iter()
                .filter(|&e| all().all(|c| modes::supported(&c.modes, e).is_some()))
                .filter_map(|e| modes::supported(&main.modes, e))
                .collect(),
        };
        let part = Part {
            id: part_id((product >> 16) as u16, product as u16),
            name: main.name.clone(),
            kind: kind(main.kind),
            zones: main.zones.clone(),
            remembers: !streams && all().any(|c| modes::remembers(&c.modes)),
            streams,
            effects,
        };
        (!part.effects.is_empty()).then_some((part, members))
    };
    products.into_iter().filter_map(part).collect()
}

/// `device_type` of OpenRGB.
fn kind(number: i32) -> DeviceKind {
    match number {
        3 => DeviceKind::Cooler,
        4 => DeviceKind::Strip,
        5 | 18 | 19 => DeviceKind::Keyboard,
        6 => DeviceKind::Mouse,
        8 | 9 => DeviceKind::Headset,
        10 => DeviceKind::Gamepad,
        16 => DeviceKind::Microphone,
        _ => DeviceKind::Lighting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn usb_known() -> *const c_char;
    }

    type Known = (String, u16, u16, i32, i32, i32, i32);

    /// The agent has the list of what this program knows without starting it.
    /// `HUB_UPDATE=1 cargo test -p hub-usb-lights` writes it again.
    #[test]
    fn the_list_of_the_agent_is_up_to_date() {
        // SAFETY: the text ends in zero and stays until the next call.
        let text = unsafe { CStr::from_ptr(usb_known()) };
        let mut known: Vec<Known> = serde_json::from_slice(text.to_bytes()).unwrap();
        known.sort_by_key(|k| (k.1, k.2, k.3, k.4, k.5, k.6, k.0.clone()));
        let mut list = String::from("# vendor, product, interface, usage page, usage, bus, name\n");
        for (name, vid, pid, interface, page, usage, bus) in &known {
            let any = |n: i32, hex: bool| match n {
                -1 => "-".into(),
                n if hex => format!("{n:x}"),
                n => n.to_string(),
            };
            list += &format!(
                "{vid:04x}\t{pid:04x}\t{}\t{}\t{}\t{}\t{}\n",
                any(*interface, false),
                any(*page, true),
                any(*usage, true),
                any(*bus, false),
                name.trim()
            );
        }
        let path = "../hub-agent/data/openrgb-usb.tsv";
        if std::env::var_os("HUB_UPDATE").is_some() {
            std::fs::write(path, &list).unwrap();
        }
        let kept = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        assert!(kept == list, "the list changed, write it again");
        assert!(known.len() > 1000, "only {} are linked", known.len());
    }

    fn mode(name: &str, flags: u32) -> Mode {
        serde_json::from_value(serde_json::json!({
            "name": name, "flags": flags, "speed": [0, 0], "brightness": [0, 0], "colors": [0, 0],
        }))
        .unwrap()
    }

    const PER_LED: u32 = 1 << 5;
    const SAVES_ITSELF: u32 = 1 << 9;

    fn controller(product: u32, leds: u16, modes: Vec<Mode>) -> Controller {
        let zones = vec![Zone { name: "All".into(), leds }];
        Controller { product, name: format!("{leds} LEDs"), kind: 5, zones, modes }
    }

    #[test]
    fn a_product_is_one_part_and_streams_only_when_all_of_it_can() {
        let direct = || vec![mode("Direct", PER_LED), mode("Rainbow Wave", 0)];
        let parts = group(&[
            controller(0x1234_0001, 5, direct()),
            controller(0x1234_0001, 100, direct()),
            controller(0x1234_0002, 1, direct()),
            controller(0x1234_0002, 1, vec![mode("Static", PER_LED)]),
            controller(0x1234_0003, 0, direct()),
        ]);
        assert_eq!(parts.len(), 2, "one has no LEDs");
        let (keyboard, members) = &parts[0];
        assert_eq!((&*keyboard.id, &*keyboard.name), ("usb:1234:0001", "100 LEDs"));
        assert!(keyboard.streams && members.len() == 2);
        assert!(keyboard.effects.iter().any(|s| s.effect == Effect::Wave));
        let other = &parts[1].0;
        assert!(!other.streams);
        assert!(other.effects.iter().all(|s| s.effect != Effect::Rainbow), "one lacks it");
    }

    #[test]
    fn never_streams_to_a_mode_that_saves_itself() {
        let saving = vec![mode("Direct", PER_LED | SAVES_ITSELF)];
        let parts = group(&[controller(1, 5, saving)]);
        assert!(!parts[0].0.streams && parts[0].0.remembers);
    }
}
