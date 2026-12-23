//! Names and kinds for devices whose own description says too little.

use hub_core::{DeviceKind, HidInfo};

pub struct Known {
    pub name: &'static str,
    pub kind: DeviceKind,
    /// Wireless, but without a driver for its battery yet.
    pub unread_battery: bool,
}

pub fn known(vid: u16, pid: u16) -> Option<Known> {
    let (name, kind, unread_battery) = match (vid, pid) {
        // Queries can make this receiver drop its headset, so it is left alone.
        (0x03F0, 0x0D93) => ("HyperX Cloud Stinger 2 Wireless", DeviceKind::Headset, true),
        (0x046D, 0x0ACB | 0x0ADF) => ("Logitech G435", DeviceKind::Headset, true),
        (0x046D, 0x0AD8) => ("Logitech G735", DeviceKind::Headset, true),
        (0x046D, 0x0AF7) => ("Logitech G PRO X 2 LIGHTSPEED", DeviceKind::Headset, true),
        (0x046D, 0x0B18) => ("Logitech G522 LIGHTSPEED", DeviceKind::Headset, true),
        (0x046D, 0x0B21) => ("Logitech G325 LIGHTSPEED", DeviceKind::Headset, true),
        (0x046D, 0x0B35) => ("ASTRO A20 X", DeviceKind::Headset, true),
        (0x046D, 0x0B39) => ("Logitech G321 LIGHTSPEED", DeviceKind::Headset, true),
        (0x040B, 0x0897) => ("Fuxi-H7", DeviceKind::Headset, true),
        (0x26CE, 0x01A2) => ("ASRock motherboard lighting", DeviceKind::Lighting, false),
        (0xAA88, 0x8666) => ("Rise Mode temperature display", DeviceKind::Display, false),
        _ => return None,
    };
    Some(Known { name, kind, unread_battery })
}

/// A query meant for the running firmware can mean "erase" to an updater.
pub fn is_bootloader(product: &str) -> bool {
    let product = product.to_lowercase();
    ["boot", "dfu", "firmware", "upgrade", "updater"].iter().any(|word| product.contains(word))
}

/// Best guess from the product name, then from what the collections say they are.
pub fn guess_kind(product: &str, collections: &[&HidInfo]) -> DeviceKind {
    let product = product.to_lowercase();
    let named = [
        ("keyboard", DeviceKind::Keyboard),
        ("mouse", DeviceKind::Mouse),
        ("trackball", DeviceKind::Mouse),
        ("microphone", DeviceKind::Microphone),
        ("headset", DeviceKind::Headset),
        ("controller", DeviceKind::Gamepad),
    ];
    if let Some((_, kind)) = named.into_iter().find(|(word, _)| product.contains(word)) {
        return kind;
    }
    let has = |usage| collections.iter().any(|c| c.usage_page == 1 && c.usage == usage);
    // Mice often expose a keyboard for macros, and keyboards a mouse for media keys.
    match () {
        () if has(0x05) || has(0x04) => DeviceKind::Gamepad,
        () if has(0x02) => DeviceKind::Mouse,
        () if has(0x06) => DeviceKind::Keyboard,
        () => DeviceKind::Other,
    }
}
