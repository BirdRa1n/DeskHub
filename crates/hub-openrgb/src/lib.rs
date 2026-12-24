//! The controllers of OpenRGB (GPL-2.0-or-later) for what is inside the computer: memory modules,
//! graphics cards and older motherboards. Only on Windows so far.
//!
//! `vendor/` is a copy and is not edited here, see `docs/protocols/openrgb.md`. Everything it
//! needs from the rest of OpenRGB is replaced in `shim/`.
#![cfg(windows)]

mod modes;

use std::collections::HashMap;
use std::ffi::{CStr, c_char};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, ensure};
use hub_core::{DeviceKind, Effect, Lighting, Part, Rgb, Supported, Zone};
use serde::Deserialize;

use modes::{Look, Mode};

#[derive(Deserialize)]
struct Found {
    devices: Vec<Controller>,
    buses: Vec<Bus>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Bus {
    pub name: String,
    /// PCI ids of the device and of the maker of the card.
    pub ids: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Controller {
    name: String,
    version: String,
    location: String,
    kind: i32,
    zones: Vec<Zone>,
    modes: Vec<Mode>,
}

unsafe extern "C" {
    fn orgb_detect() -> *const c_char;
    fn orgb_apply(
        controller: usize,
        mode: usize,
        look: *const Look,
        colors: *const u32,
        count: usize,
        color: u32,
    ) -> bool;
    fn orgb_has_pawnio() -> bool;
}

/// Whether PawnIO is installed, the driver that reaches the memory modules.
pub fn has_pawnio() -> bool {
    // SAFETY: takes nothing.
    unsafe { orgb_has_pawnio() }
}

/// What was found. Stays on the thread that looked for it.
pub struct Hardware {
    controllers: Vec<Controller>,
    /// With the controllers that make up each part.
    parts: Vec<(Part, Vec<usize>)>,
    pub buses: Vec<Bus>,
    _here: std::marker::PhantomData<*const ()>,
}

impl Hardware {
    /// Takes about three seconds, and works once per process. Memory modules need an
    /// administrator.
    pub fn detect() -> Result<Self> {
        static DONE: AtomicBool = AtomicBool::new(false);
        ensure!(!DONE.swap(true, Ordering::Relaxed), "the hardware was already looked for");
        // SAFETY: called once. The text ends in zero and is never freed.
        let text = unsafe {
            let text = orgb_detect();
            ensure!(!text.is_null(), "the search for lights failed");
            CStr::from_ptr(text)
        };
        let found: Found = serde_json::from_slice(text.to_bytes())?;
        let parts = group(&found.devices);
        Ok(Self {
            controllers: found.devices,
            parts,
            buses: found.buses,
            _here: std::marker::PhantomData,
        })
    }

    pub fn parts(&self) -> Vec<Part> {
        self.parts.iter().map(|(part, _)| part.clone()).collect()
    }

    /// For a report: what each controller says it is.
    pub fn details(&self) -> impl Iterator<Item = String> {
        self.controllers.iter().map(|c| format!("{} {} ({})", c.name, c.version, c.location))
    }

    /// Nothing is saved on the hardware, except where it saves everything by itself.
    pub fn apply(&self, id: &str, lighting: &Lighting) -> Result<()> {
        let part = self.parts.iter().find(|(part, _)| part.id == id);
        let (_, controllers) = part.context("this part is not in the computer")?;
        for &at in controllers {
            let command = modes::command(&self.controllers[at].modes, lighting)
                .context("it does not have this effect")?;
            // SAFETY: the pointers live during the call. The indices come from the bridge, which
            // checks them again.
            let done = unsafe {
                orgb_apply(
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
        Ok(())
    }
}

/// `device_type` of OpenRGB.
const DRAM: i32 = 1;
const GPU: i32 = 2;

/// Equal memory modules count as one, with a zone for each: they are lit together.
fn group(controllers: &[Controller]) -> Vec<(Part, Vec<usize>)> {
    let mut groups: Vec<(&Controller, Vec<usize>)> = Vec::new();
    for (at, controller) in controllers.iter().enumerate() {
        let leds: u16 = controller.zones.iter().map(|z| z.leds).sum();
        if leds == 0 || effects(controller).is_empty() {
            continue;
        }
        let same = |(first, _): &&mut (&Controller, Vec<usize>)| {
            controller.kind == DRAM
                && first.kind == DRAM
                && first.name == controller.name
                && first.modes == controller.modes
        };
        match groups.iter_mut().find(same) {
            Some((_, members)) => members.push(at),
            None => groups.push((controller, vec![at])),
        }
    }
    let mut used: HashMap<String, usize> = HashMap::new();
    let part = |(first, members): (&Controller, Vec<usize>)| {
        let zones = match first.kind {
            DRAM => (1..)
                .zip(&members)
                .map(|(number, &at)| Zone {
                    name: format!("Module {number}"),
                    leds: controllers[at].zones.iter().map(|z| z.leds).sum(),
                })
                .collect(),
            _ => first.zones.clone(),
        };
        // The chip has this name in modules of many makers.
        let name = if first.name == "ENE DRAM" { "RGB memory" } else { &first.name };
        let id = format!("inside:{}", slug(name));
        let count = used.entry(id.clone()).or_default();
        *count += 1;
        let part = Part {
            id: if *count == 1 { id } else { format!("{id}#{count}") },
            name: name.into(),
            kind: match first.kind {
                DRAM => DeviceKind::Memory,
                GPU => DeviceKind::Graphics,
                _ => DeviceKind::Lighting,
            },
            effects: effects(first),
            zones,
            remembers: modes::remembers(&first.modes),
            streams: false,
        };
        (part, members)
    };
    groups.into_iter().map(part).collect()
}

fn effects(controller: &Controller) -> Vec<Supported> {
    Effect::ALL.into_iter().filter_map(|e| modes::supported(&controller.modes, e)).collect()
}

fn slug(name: &str) -> String {
    let words = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    words.map(str::to_ascii_lowercase).collect::<Vec<_>>().join("-")
}

/// As OpenRGB keeps colors.
fn packed(color: Rgb) -> u32 {
    u32::from(color.0) | u32::from(color.1) << 8 | u32::from(color.2) << 16
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn orgb_transfer_allowed(
            a: u8,
            write: bool,
            command: u8,
            size: i32,
            data: *const u8,
        ) -> bool;
        fn orgb_known() -> usize;
    }

    #[test]
    fn every_detector_is_linked() {
        // SAFETY: takes nothing.
        assert!(unsafe { orgb_known() } > 900);
    }

    fn write(address: u8, command: u8, size: i32, value: u8) -> bool {
        // SAFETY: `value` lives during the call.
        unsafe { orgb_transfer_allowed(address, true, command, size, &value) }
    }

    /// What protects the chip that describes a memory module.
    #[test]
    fn never_writes_to_the_description_of_a_module() {
        for address in 0x50..=0x57 {
            for command in 0..=255 {
                for size in 1..=8 {
                    let page = size == 2 && command == 0x0B;
                    assert_eq!(write(address, command, size, 3), page, "{address:x} {command:x}");
                }
            }
            assert!(!write(address, 0x0B, 2, 8), "there are only eight pages");
        }
        for address in 0x30..=0x35 {
            assert!((0..=8).all(|size| !write(address, 0, size, 0)), "{address:x}");
        }
        assert!(write(0x36, 0, 1, 0) && write(0x37, 0, 2, 0xFF), "selects what is read");
        assert!(!write(0x36, 1, 2, 0));
        assert!(write(0x70, 0, 3, 0), "the lights");
        // SAFETY: reads take no data.
        assert!(unsafe { orgb_transfer_allowed(0x50, false, 0, 2, std::ptr::null()) });
    }

    fn controller(name: &str, kind: i32, leds: u16) -> Controller {
        Controller {
            name: name.into(),
            version: String::new(),
            location: String::new(),
            kind,
            zones: vec![Zone { name: "All".into(), leds }],
            modes: modes::tests::ene(),
        }
    }

    #[test]
    fn equal_modules_are_one_part() {
        let mut other = controller("Fury", DRAM, 10);
        other.modes.truncate(3);
        let found = [
            controller("ENE DRAM", DRAM, 5),
            controller("ASUS TUF RTX 4070", GPU, 1),
            controller("ENE DRAM", DRAM, 8),
            other,
            controller("ASUS TUF RTX 4070", GPU, 1),
            controller("ENE DRAM", DRAM, 0),
        ];
        let parts = group(&found);
        let ids: Vec<_> = parts.iter().map(|(p, of)| (&*p.id, p.kind, &of[..])).collect();
        assert_eq!(
            ids,
            [
                ("inside:rgb-memory", DeviceKind::Memory, &[0, 2][..]),
                ("inside:asus-tuf-rtx-4070", DeviceKind::Graphics, &[1]),
                ("inside:fury", DeviceKind::Memory, &[3]),
                ("inside:asus-tuf-rtx-4070#2", DeviceKind::Graphics, &[4]),
            ]
        );
        let leds: Vec<_> = parts[0].0.zones.iter().map(|z| (&*z.name, z.leds)).collect();
        assert_eq!(leds, [("Module 1", 5), ("Module 2", 8)]);
    }
}
