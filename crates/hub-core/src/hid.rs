#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Bus {
    Usb,
    Bluetooth,
    #[default]
    Other,
}

/// Bytes per report, counting the report id. All zero when the system does not tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReportSizes {
    pub input: u16,
    pub output: u16,
    pub feature: u16,
}

/// One HID top-level collection. A physical device usually exposes several.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HidInfo {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub bus: Bus,
    /// USB interface number, -1 when unknown.
    pub interface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub product: String,
    pub sizes: ReportSizes,
}

impl HidInfo {
    /// Whether both are collections of one interface of the same unit. Tells apart two
    /// receivers with the same product id.
    pub fn same_interface(&self, other: &Self) -> bool {
        self.path == other.path
            || interface_key(&self.path).is_some_and(|key| Some(key) == interface_key(&other.path))
    }
}

/// On Windows the collections of one interface differ only in `&colNN` and in the last number
/// of the instance: `\\?\hid#vid_046d&pid_c547&mi_02&col01#8&2a2b3c4d&0&0000#{guid}`.
fn interface_key(path: &str) -> Option<(String, String)> {
    let path = path.to_ascii_lowercase();
    let mut parts = path.split('#').skip(1);
    let (hardware, instance, _guid) = (parts.next()?, parts.next()?, parts.next()?);
    let hardware = hardware.split("&col").next()?;
    let instance = instance.rsplit_once('&').map_or(instance, |(unit, _)| unit);
    Some((hardware.into(), instance.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_collections_by_unit_and_interface() {
        let at = |path: &str| HidInfo { path: path.into(), ..Default::default() };
        let short = at(r"\\?\hid#vid_046d&pid_c547&mi_02&col01#8&2a2b3c4d&0&0000#{4d1e}");
        let long = at(r"\\?\HID#VID_046D&PID_C547&MI_02&Col02#8&2a2b3c4d&0&0001#{4d1e}");
        let other_unit = at(r"\\?\hid#vid_046d&pid_c547&mi_02&col02#8&99999999&0&0001#{4d1e}");
        let other_interface = at(r"\\?\hid#vid_046d&pid_c547&mi_01&col01#8&2a2b3c4d&0&0000#{4d1e}");
        assert!(short.same_interface(&long));
        assert!(!short.same_interface(&other_unit));
        assert!(!short.same_interface(&other_interface));
        assert!(at("/dev/hidraw3").same_interface(&at("/dev/hidraw3")));
        assert!(!at("/dev/hidraw3").same_interface(&at("/dev/hidraw4")));
    }
}
