//! Runs the controllers of OpenRGB (GPL-2.0-or-later) for USB devices, away from the agent: most
//! users never need them, and one that fails takes nothing else with it.
//!
//! `vendor/` is a copy and is not edited here, see `docs/protocols/openrgb-usb.md`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod lights;
#[cfg(windows)]
#[path = "../../hub-openrgb/src/modes.rs"]
mod modes;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    lights::serve()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This is only used on Windows so far.");
}

/// As OpenRGB keeps colors.
#[cfg(windows)]
fn packed(color: hub_core::Rgb) -> u32 {
    u32::from(color.0) | u32::from(color.1) << 8 | u32::from(color.2) << 16
}
