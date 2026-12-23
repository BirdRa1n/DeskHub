//! Access to HID devices behind traits, so protocol code can be tested without hardware.

#[cfg(windows)]
mod windows;

use std::ffi::CString;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use hub_core::{Bus, HidInfo};

pub trait HidTransport {
    fn enumerate(&mut self) -> Result<Vec<HidInfo>>;
    fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>>;
    /// Vendor and product ids of present devices that another program holds exclusively.
    /// `enumerate` cannot see them. `visible` is what it returned.
    fn blocked(&self, visible: &[HidInfo]) -> Vec<(u16, u16)> {
        let _ = visible;
        Vec::new()
    }
}

/// Calls `notify` whenever a HID device arrives or leaves, until the process ends.
/// Returns false on systems without support yet: callers must rely on their polling.
pub fn watch_changes(notify: impl Fn() + Send + Sync + 'static) -> Result<bool> {
    #[cfg(windows)]
    return windows::watch_changes(Box::new(notify)).map(|()| true);
    #[cfg(not(windows))]
    {
        drop(notify);
        Ok(false)
    }
}

/// Buffers follow hidapi: byte 0 of what is sent is the report id (0 when unnumbered), and `read`
/// leaves that 0 out. Reports shorter than the device expects are padded with zeros.
pub trait HidDevice {
    fn send_feature(&self, data: &[u8]) -> Result<()>;
    fn get_feature(&self, buf: &mut [u8]) -> Result<usize>;
    /// Returns 0 on timeout.
    fn read(&self, buf: &mut [u8], timeout: Duration) -> Result<usize>;
    /// Sends an output report.
    fn write(&self, _data: &[u8]) -> Result<()> {
        bail!("output reports are not supported")
    }
    /// Asks for the current input report; byte 0 of `buf` is its id.
    fn get_input(&self, _buf: &mut [u8]) -> Result<usize> {
        bail!("input reports cannot be requested")
    }
}

/// hidapi keeps its last error in a global, so threads must take turns to list and open.
static TURN: Mutex<()> = Mutex::new(());

pub struct HidApiTransport {
    api: hidapi::HidApi,
    /// `HidApi::new` already scanned, so the first `enumerate` must not scan again.
    fresh: bool,
}

impl HidApiTransport {
    pub fn new() -> Result<Self> {
        let _turn = TURN.lock().unwrap();
        let api = hidapi::HidApi::new().context("cannot start hidapi")?;
        Ok(Self { api, fresh: true })
    }
}

impl HidTransport for HidApiTransport {
    fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
        if !std::mem::take(&mut self.fresh) {
            let _turn = TURN.lock().unwrap();
            self.api.refresh_devices().context("cannot enumerate HID devices")?;
        }
        Ok(self
            .api
            .device_list()
            .map(|d| HidInfo {
                #[cfg(windows)]
                sizes: windows::report_sizes(&d.path().to_string_lossy()).unwrap_or_default(),
                #[cfg(not(windows))]
                sizes: Default::default(),
                path: d.path().to_string_lossy().into_owned(),
                vid: d.vendor_id(),
                pid: d.product_id(),
                bus: match d.bus_type() {
                    hidapi::BusType::Usb => Bus::Usb,
                    hidapi::BusType::Bluetooth => Bus::Bluetooth,
                    _ => Bus::Other,
                },
                interface: d.interface_number(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                product: d.product_string().unwrap_or_default().to_owned(),
            })
            .collect())
    }

    fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>> {
        let path = CString::new(info.path.as_str())?;
        let _turn = TURN.lock().unwrap();
        let device = self.api.open_path(&path).with_context(|| {
            format!("cannot open {:04X}:{:04X} interface {}", info.vid, info.pid, info.interface)
        })?;
        Ok(Box::new(HidApiDevice(device)))
    }

    #[cfg(windows)]
    fn blocked(&self, visible: &[HidInfo]) -> Vec<(u16, u16)> {
        windows::blocked(visible)
    }
}

struct HidApiDevice(hidapi::HidDevice);

impl HidDevice for HidApiDevice {
    fn send_feature(&self, data: &[u8]) -> Result<()> {
        Ok(self.0.send_feature_report(data)?)
    }

    fn get_feature(&self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.0.get_feature_report(buf)?)
    }

    fn read(&self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        Ok(self.0.read_timeout(buf, millis)?)
    }

    fn write(&self, data: &[u8]) -> Result<()> {
        self.0.write(data)?;
        Ok(())
    }

    fn get_input(&self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.0.get_input_report(buf)?)
    }
}
