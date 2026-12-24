//! Fans and temperatures inside the computer. `control` decides, the others reach the hardware.
//! Runs in the helper, because Windows asks for an administrator. Only on Windows so far.

pub mod control;
pub mod cpu;
pub mod nct;
#[cfg(windows)]
mod nvidia;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{has_pawnio, open};

/// The sensor that protects every fan of a motherboard.
pub const CPU: &str = "cpu";
