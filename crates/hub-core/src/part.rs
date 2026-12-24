use serde::{Deserialize, Serialize};

use crate::{DeviceKind, Supported, Zone};

/// Something inside the computer with lights, reached by the helper: memory modules or a
/// graphics card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub effects: Vec<Supported>,
    pub zones: Vec<Zone>,
    /// Keeps its lights after power off, so they are not sent again at every start.
    pub remembers: bool,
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
