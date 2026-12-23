//! Types shared by every process. No I/O here.

mod battery;
pub mod branding;
mod device;

pub use battery::{BatteryReading, Outcome};
pub use device::{DeviceSummary, HidInfo, summarize};
