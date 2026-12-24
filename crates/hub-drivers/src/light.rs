//! Devices whose lights can be controlled.

use crate::rongyuan;
use anyhow::{Result, bail};
use hub_core::{HidInfo, Lighting, Rgb, Supported, Zone};
use hub_transport::HidTransport;

pub trait LightDriver: Sync {
    /// True for one collection per unit, and only for exact products: these are written to.
    fn matches(&self, info: &HidInfo) -> bool;
    fn effects(&self) -> Vec<Supported>;
    /// Whether the device runs the effects itself, with `Light::apply`, and remembers the last
    /// one. Each change may wear its memory, so nothing is ever sent without a choice of the
    /// user. The others get frames, with `Light::write`.
    fn onboard(&self) -> bool;
    /// Programs that also control this product, besides those that control everything: file
    /// name without extension, and name to show.
    fn rivals(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
    fn open(&self, transport: &dyn HidTransport, info: &HidInfo) -> Result<Box<dyn Light>>;
}

pub trait Light {
    fn zones(&self) -> Vec<Zone>;
    fn apply(&self, _: &Lighting) -> Result<()> {
        bail!("this device has no effects of its own")
    }
    /// One color per LED, zone after zone.
    fn write(&self, _: &[Rgb]) -> Result<()> {
        bail!("this device takes no frames")
    }
}

static DRIVERS: &[&dyn LightDriver] = &[
    &crate::asrock::Polychrome,
    &crate::rongyuan_lights::Rongyuan,
    &crate::dualshock4::LightBar,
    &crate::via::Via,
    &crate::dareu::Dareu,
];

/// Whether the drivers here are the ones for this product. Some only know its lights after they
/// asked for the model, and some models have none.
pub fn has_own_lights(info: &HidInfo) -> bool {
    light_driver_for(info).is_some() || rongyuan::is_receiver(info) || rongyuan::is_keyboard(info)
}

pub fn light_driver_for(info: &HidInfo) -> Option<&'static dyn LightDriver> {
    DRIVERS.iter().copied().find(|d| d.matches(info))
}
