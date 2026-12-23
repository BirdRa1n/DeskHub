use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One HID top-level collection. A physical device usually exposes several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidInfo {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    /// USB interface number, -1 when unknown.
    pub interface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub product: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSummary {
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub collections: usize,
}

/// Groups collections by product. Identical units are merged: telling them apart needs a physical
/// container id, which the transport does not expose yet.
pub fn summarize(infos: &[HidInfo]) -> Vec<DeviceSummary> {
    let mut groups: BTreeMap<(u16, u16), DeviceSummary> = BTreeMap::new();
    for info in infos {
        let entry = groups.entry((info.vid, info.pid)).or_insert_with(|| DeviceSummary {
            vid: info.vid,
            pid: info.pid,
            name: String::new(),
            collections: 0,
        });
        entry.collections += 1;
        if entry.name.is_empty() {
            entry.name = info.product.trim().to_owned();
        }
    }
    groups.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(vid: u16, pid: u16, product: &str) -> HidInfo {
        HidInfo {
            path: String::new(),
            vid,
            pid,
            interface: 0,
            usage_page: 1,
            usage: 6,
            product: product.into(),
        }
    }

    #[test]
    fn groups_collections_and_takes_first_real_name() {
        let list = summarize(&[info(2, 1, " "), info(1, 1, "Mouse"), info(2, 1, "Keyboard ")]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].name.as_str(), list[0].collections), ("Mouse", 1));
        assert_eq!((list[1].name.as_str(), list[1].collections), ("Keyboard", 2));
    }
}
