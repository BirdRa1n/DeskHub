//! Device protocols, one module per family. See `docs/protocols/` for origins.

mod asrock;
mod boards;
#[cfg(windows)]
mod borrowed;
pub mod catalog;
mod corsair;
mod dareu;
mod dualshock4;
mod hyperx;
mod light;
mod logitech;
pub mod playstation;
mod query;
mod razer;
pub mod rongyuan;
mod rongyuan_lights;
mod steelseries;
#[cfg(test)]
mod testing;
mod via;
#[cfg(windows)]
mod xbox;
pub mod xenta;

use anyhow::Result;
use hub_core::{BatteryReading, DeviceKind, HidInfo, Link};
use hub_transport::HidTransport;
pub use light::{Light, LightDriver, has_own_lights, light_driver_for};

/// One battery found behind a HID collection. A receiver can serve several devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Tells apart the devices of one receiver.
    pub slot: String,
    /// Identifies the device itself, however it is connected: its cable and its receiver then
    /// show up as one device.
    pub unit: Option<String>,
    /// The `unit` that this most likely is, for a place where nothing was ever seen.
    pub guess: Option<String>,
    /// `None` when this poll could not tell the model.
    pub name: Option<String>,
    /// `Other` without a name means that only a device known from before is worth showing.
    pub kind: DeviceKind,
    pub link: Link,
    pub reading: BatteryReading,
    pub coarse: bool,
}

impl Found {
    fn new(name: &str, kind: DeviceKind, link: Link, reading: BatteryReading) -> Self {
        Self {
            slot: "device".into(),
            unit: None,
            guess: None,
            name: Some(name.into()),
            kind,
            link,
            reading,
            coarse: false,
        }
    }
}

pub trait Driver: Sync {
    /// Whether the driver polls this collection. True for one collection per unit: `present`
    /// has every collection in the system.
    ///
    /// Must accept only exact products, or a protocol that the device itself announces: a query
    /// meant for one device can upset another.
    fn matches(&self, info: &HidInfo, present: &[HidInfo]) -> bool;
    /// Blocks for up to a few seconds. No answer is an error; an empty list means that a
    /// receiver answered and nothing with a battery is connected to it.
    fn poll(
        &self,
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>>;
    /// Whether it never sends anything, and so cannot wake a sleeping device.
    fn listens(&self) -> bool {
        false
    }
    /// False when it only recognizes devices, so that another driver may read their level.
    fn reads_battery(&self) -> bool {
        true
    }
}

static DRIVERS: &[&dyn Driver] = &[
    &playstation::PlayStation,
    &rongyuan::Receiver,
    &rongyuan::Cable,
    &xenta::Xenta,
    &logitech::Logitech,
    &razer::Razer,
    &steelseries::SteelSeries,
    &corsair::Corsair,
    &hyperx::HyperX,
    &dareu::Dareu,
    #[cfg(windows)]
    &xbox::Xbox,
    &via::Via,
];

/// Finds more devices on its own, without a collection to poll. Slow and to be used last.
pub fn fallback() -> Option<&'static dyn Driver> {
    #[cfg(windows)]
    return Some(&borrowed::Borrowed);
    #[cfg(not(windows))]
    None
}

pub fn driver_for(info: &HidInfo, present: &[HidInfo]) -> Option<&'static dyn Driver> {
    DRIVERS.iter().copied().find(|d| d.matches(info, present))
}
