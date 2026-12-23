//! What the request and reply protocols have in common.

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use hub_core::HidInfo;
use hub_transport::{HidDevice, HidTransport};

use crate::Found;

/// A protocol and the exact products that speak it.
pub struct Model {
    pub vid: u16,
    pub pids: &'static [u16],
    /// Which collection carries the protocol.
    pub accept: fn(&HidInfo) -> bool,
    pub read: fn(&dyn HidDevice, &HidInfo) -> Result<Vec<Found>>,
}

impl Model {
    fn accepts(&self, info: &HidInfo) -> bool {
        self.vid == info.vid && self.pids.contains(&info.pid) && (self.accept)(info)
    }

    pub fn matches(models: &[Self], info: &HidInfo, present: &[HidInfo]) -> bool {
        models.iter().any(|m| m.accepts(info) && is_first(info, present, |i| m.accepts(i)))
    }

    /// Several collections can look right; the first that answers wins.
    pub fn poll(
        models: &[Self],
        transport: &dyn HidTransport,
        info: &HidInfo,
        present: &[HidInfo],
    ) -> Result<Vec<Found>> {
        let mut failure = no_answer();
        for model in models.iter().filter(|m| m.accepts(info)) {
            for candidate in same_product(info, present).filter(|i| model.accepts(i)) {
                let result =
                    transport.open(candidate).and_then(|device| (model.read)(&*device, candidate));
                match result {
                    Ok(found) => return Ok(found),
                    Err(error) => failure = error,
                }
            }
        }
        Err(failure)
    }
}

pub fn same_product<'a>(
    info: &HidInfo,
    present: &'a [HidInfo],
) -> impl Iterator<Item = &'a HidInfo> + use<'a> {
    let ids = (info.vid, info.pid);
    present.iter().filter(move |i| (i.vid, i.pid) == ids)
}

/// Picks one collection per product, so a product is polled once.
pub fn is_first(info: &HidInfo, present: &[HidInfo], accept: impl Fn(&HidInfo) -> bool) -> bool {
    same_product(info, present).find(|i| accept(i)).is_none_or(|first| first == info)
}

pub fn no_answer() -> anyhow::Error {
    anyhow!("no answer")
}

/// Milliseconds. Tests answer at once, so there the waits are only long enough to expire.
pub const fn ms(millis: u64) -> Duration {
    Duration::from_millis(if cfg!(test) { millis.div_ceil(25) } else { millis })
}

/// Drops reports that were already waiting.
pub fn drain(device: &dyn HidDevice) -> Result<()> {
    let mut buf = [0u8; 256];
    for _ in 0..64 {
        if device.read(&mut buf, Duration::ZERO)? == 0 {
            break;
        }
    }
    Ok(())
}

/// Sends `request` and returns the first report that `accept` takes, skipping what the device
/// says to other programs. `None` when nothing fits in time.
pub fn query(
    device: &dyn HidDevice,
    request: &[u8],
    timeout: Duration,
    accept: impl FnMut(&[u8]) -> bool,
) -> Result<Option<Vec<u8>>> {
    drain(device)?;
    device.write(request)?;
    wait_for(device, timeout, accept)
}

pub fn wait_for(
    device: &dyn HidDevice,
    timeout: Duration,
    mut accept: impl FnMut(&[u8]) -> bool,
) -> Result<Option<Vec<u8>>> {
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 256];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let len = device.read(&mut buf, left)?;
        if len > 0 && accept(&buf[..len]) {
            return Ok(Some(buf[..len].to_vec()));
        }
        if left.is_zero() {
            return Ok(None);
        }
    }
}

/// A level that the protocol sends as a percentage. Anything else is unknown, never clamped.
pub fn percent(value: u8) -> Option<u8> {
    Some(value).filter(|v| *v <= 100)
}

/// Maps `low..=high` to 0 to 100.
pub fn scale(value: u8, low: u8, high: u8) -> u8 {
    let steps = u32::from(value.clamp(low, high) - low) * 100;
    (steps / u32::from(high - low)) as u8
}

/// Reads a level off a discharge curve: `(millivolts, percent)`, highest voltage first.
pub fn interpolate(millivolts: u16, curve: &[(u16, u8)]) -> u8 {
    if millivolts >= curve[0].0 {
        return curve[0].1;
    }
    for pair in curve.windows(2) {
        let [(high, above), (low, below)] = [pair[0], pair[1]];
        if millivolts >= low {
            let part = u32::from(above - below) * u32::from(millivolts - low);
            return below + (part / u32::from(high - low)) as u8;
        }
    }
    curve[curve.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_and_interpolates_within_limits() {
        assert_eq!([0, 2, 4, 9].map(|v| scale(v, 0, 4)), [0, 50, 100, 100]);
        assert_eq!(scale(0x10, 0x64, 0x9A), 0);
        let curve = [(4100, 100), (3850, 50), (3300, 0)];
        let levels = [5000, 4100, 3975, 3850, 3300, 0].map(|mv| interpolate(mv, &curve));
        assert_eq!(levels, [100, 100, 75, 50, 0, 0]);
    }
}
