//! Types shared by every process. No I/O here.

mod battery;
pub mod branding;
mod computer;
mod desk;
mod device;
mod fan;
mod hid;
mod language;
mod lighting;
mod part;
mod power;
mod update;

pub use battery::{BatteryReading, Outcome};
pub use computer::{Unit, UnitKind};
pub use desk::{Desk, Path, Place, Profile};
pub use device::{
    AlertRule, DeviceKind, DeviceState, Level, Link, SAMPLE_INTERVAL, Sample, Snapshot, Status,
};
pub use fan::{
    CurvePoint, Fan, FanFault, FanMode, FanReport, FanRule, FanState, Sensor, percent_at,
};
pub use hid::{Bus, HidInfo, ReportSizes};
pub use language::{Language, local_name};
pub use lighting::{
    Direction, Effect, LightStatus, Lighting, Lights, Rgb, Supported, Zone, frame, nearest,
};
pub use part::{Borrowed, BorrowedState, HelperState, Part};
pub use power::{Charge, Design, Ground, Mode, Palette, Power, Settings, duration};
pub use update::{NewVersion, Update, UpdateStep};
