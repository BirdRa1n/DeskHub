//! The battery drivers of Wireless-Device-Battery-Monitor (BatteryHub by krisgfx9, GPL-3.0), as
//! they are, for the many devices that `hub-drivers` does not know. Only on Windows so far.
//!
//! `vendor/` is a copy and is not edited here, see `docs/protocols/wdbm.md`.
#![cfg(windows)]

use std::ffi::c_void;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Other,
    Mouse,
    Headset,
    Keyboard,
    Gamepad,
    Phone,
    Microphone,
    Speaker,
    Touchpad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Stable across polls and restarts.
    pub key: String,
    pub name: String,
    /// Vendor and product id, 0 when there are none.
    pub ids: (u16, u16),
    pub kind: Kind,
    pub percent: Option<u8>,
    /// On external power, also when full. `None` when the device does not tell.
    pub charging: Option<bool>,
    pub asleep: bool,
    /// Whether it has a link to its receiver.
    pub connected: bool,
    /// The level comes in few steps or is estimated from the voltage.
    pub coarse: bool,
    /// How it is connected, in English.
    pub via: String,
}

#[repr(C)]
struct Raw {
    key: *const u16,
    name: *const u16,
    vid: u16,
    pid: u16,
    kind: u8,
    percent: i16,
    charging: bool,
    full: bool,
    charge_known: bool,
    asleep: bool,
    connected: bool,
    coarse: bool,
    via: *const u16,
}

unsafe extern "C" {
    fn wdbm_poll(
        skip: *const u32,
        skipped: usize,
        found: unsafe extern "C" fn(*mut c_void, *const Raw),
        data: *mut c_void,
    );
    fn wdbm_shutdown();
}

/// # Safety
/// `text` must be null or point to a string that ends in zero.
unsafe fn text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: stays inside the string, which ends in zero.
    unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    }
}

unsafe extern "C" fn found(data: *mut c_void, raw: *const Raw) {
    // SAFETY: `poll` passes its own list, and the bridge a device that lives during the call.
    let (list, raw) = unsafe { (&mut *data.cast::<Vec<Device>>(), &*raw) };
    let kind = match raw.kind {
        1 => Kind::Mouse,
        2 => Kind::Headset,
        3 => Kind::Keyboard,
        4 => Kind::Gamepad,
        5 => Kind::Phone,
        6 => Kind::Microphone,
        7 => Kind::Speaker,
        8 => Kind::Touchpad,
        _ => Kind::Other,
    };
    list.push(Device {
        // SAFETY: the bridge's strings end in zero.
        key: unsafe { text(raw.key) },
        name: unsafe { text(raw.name) },
        ids: (raw.vid, raw.pid),
        kind,
        percent: u8::try_from(raw.percent).ok().filter(|p| *p <= 100),
        charging: raw.charge_known.then_some(raw.charging || raw.full),
        asleep: raw.asleep,
        connected: raw.connected,
        coarse: raw.coarse,
        via: unsafe { text(raw.via) },
    });
}

/// Reads every device that a driver knows, except the products in `skip`. Takes up to several
/// seconds. The drivers keep state between calls, so always call it from the same thread.
pub fn poll(skip: &[(u16, u16)]) -> Vec<Device> {
    let skip: Vec<u32> = skip.iter().map(|&(v, p)| u32::from(v) << 16 | u32::from(p)).collect();
    let mut list: Vec<Device> = Vec::new();
    // SAFETY: the pointers live during the call, and `found` gets back the list it expects.
    unsafe { wdbm_poll(skip.as_ptr(), skip.len(), found, (&raw mut list).cast()) };
    list
}

/// Closes the sessions that some drivers keep open.
pub fn shutdown() {
    // SAFETY: takes nothing.
    unsafe { wdbm_shutdown() };
}
