//! Protocol of the process that runs the controllers of OpenRGB for USB devices. The agent starts
//! it and talks to it through its standard input and output. It ends when the input ends.
//! The answers are those of the helper.

use hub_core::{Lighting, Rgb};
use serde::{Deserialize, Serialize};

pub use crate::helper::Response;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// The first one, and only once: opens these products, by vendor and product. Every other
    /// device stays out of reach of the controllers.
    Find {
        products: Vec<(u16, u16)>,
    },
    /// What was found so far. A sleeping device can come later.
    Parts,
    Apply {
        id: String,
        lighting: Lighting,
    },
    /// One color for each LED.
    Show {
        id: String,
        colors: Vec<Rgb>,
    },
}

/// The id of the part for a product.
pub fn part_id(vid: u16, pid: u16) -> String {
    format!("usb:{vid:04x}:{pid:04x}")
}
