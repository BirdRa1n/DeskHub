use serde::{Deserialize, Serialize};

use crate::{DeviceKind, Supported, Zone};

/// Something with lights that another process controls: memory modules and graphics cards, or USB
/// devices with the controllers of OpenRGB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub effects: Vec<Supported>,
    pub zones: Vec<Zone>,
    /// Keeps its lights after power off, so they are not sent again at every start.
    pub remembers: bool,
    /// Takes frames, so this program runs its effects.
    #[serde(default)]
    pub streams: bool,
}

/// The optional service that reaches them, because Windows asks for an administrator.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelperState {
    /// There is none for this system or in this copy.
    #[default]
    Unavailable,
    /// Not installed.
    Off,
    /// Being started or looking for hardware.
    Looking,
    On {
        /// Whether the driver for memory modules is installed.
        pawnio: bool,
    },
    /// Waits, because this program controls the same lights.
    InUse(String),
    /// Of another version of the app.
    Outdated,
    Failed(String),
}

/// The control of a USB device with the controllers of OpenRGB, which the user turns on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Borrowed {
    /// Vendor and product, as `1234:abcd`: the device itself, or its cable and its receiver.
    pub products: Vec<String>,
    pub state: BorrowedState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BorrowedState {
    /// The controllers know this device, but nothing is sent to it.
    #[default]
    Off,
    /// Being opened.
    Looking,
    On,
    /// It does not answer yet.
    Silent,
    /// Waits, because this program controls the same lights.
    InUse(String),
    Failed(String),
}
