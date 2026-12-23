//! Access to HID devices behind traits, so protocol code can be tested without hardware.

use std::ffi::CString;
use std::time::Duration;

use anyhow::{Context, Result};
use hub_core::HidInfo;

pub trait HidTransport {
    fn enumerate(&mut self) -> Result<Vec<HidInfo>>;
    fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>>;
}

/// Buffers follow hidapi: byte 0 of a feature report is the report id (0 when unnumbered).
pub trait HidDevice {
    fn send_feature(&self, data: &[u8]) -> Result<()>;
    fn get_feature(&self, buf: &mut [u8]) -> Result<usize>;
    /// Returns 0 on timeout.
    fn read(&self, buf: &mut [u8], timeout: Duration) -> Result<usize>;
}

pub struct HidApiTransport {
    api: hidapi::HidApi,
    /// `HidApi::new` already scanned, so the first `enumerate` must not scan again.
    fresh: bool,
}

impl HidApiTransport {
    pub fn new() -> Result<Self> {
        let api = hidapi::HidApi::new().context("cannot start hidapi")?;
        Ok(Self { api, fresh: true })
    }
}

impl HidTransport for HidApiTransport {
    fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
        if !std::mem::take(&mut self.fresh) {
            self.api.refresh_devices().context("cannot enumerate HID devices")?;
        }
        Ok(self
            .api
            .device_list()
            .map(|d| HidInfo {
                path: d.path().to_string_lossy().into_owned(),
                vid: d.vendor_id(),
                pid: d.product_id(),
                interface: d.interface_number(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                product: d.product_string().unwrap_or_default().to_owned(),
            })
            .collect())
    }

    fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>> {
        let path = CString::new(info.path.as_str())?;
        let device = self.api.open_path(&path).with_context(|| {
            format!("cannot open {:04X}:{:04X} interface {}", info.vid, info.pid, info.interface)
        })?;
        Ok(Box::new(HidApiDevice(device)))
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
}
