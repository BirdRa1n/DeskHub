//! A device that answers from a script.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Context, Result};
use hub_core::{Bus, HidInfo, ReportSizes};
use hub_transport::{HidDevice, HidTransport};

use crate::Found;

/// Gets each request and returns the reports it causes, or `None` when sending fails.
type Script = Rc<dyn Fn(&HidInfo, &[u8]) -> Option<Vec<Vec<u8>>>>;

pub struct Fake(Script);

impl Fake {
    pub fn new(script: impl Fn(&HidInfo, &[u8]) -> Option<Vec<Vec<u8>>> + 'static) -> Self {
        Self(Rc::new(script))
    }

    /// Polls as the agent does, through the driver that takes the first collection.
    pub fn poll(&self, present: &[HidInfo]) -> Result<Vec<Found>> {
        let (info, driver) = present
            .iter()
            .find_map(|i| Some((i, crate::driver_for(i, present)?)))
            .context("no driver takes this")?;
        driver.poll(self, info, present)
    }
}

impl HidTransport for Fake {
    fn enumerate(&mut self) -> Result<Vec<HidInfo>> {
        unreachable!()
    }
    fn open(&self, info: &HidInfo) -> Result<Box<dyn HidDevice>> {
        Ok(Box::new(FakeDevice {
            info: info.clone(),
            script: self.0.clone(),
            queue: RefCell::default(),
        }))
    }
}

struct FakeDevice {
    info: HidInfo,
    script: Script,
    queue: RefCell<VecDeque<Vec<u8>>>,
}

impl FakeDevice {
    fn take(&self, buf: &mut [u8]) -> usize {
        let Some(report) = self.queue.borrow_mut().pop_front() else { return 0 };
        buf[..report.len()].copy_from_slice(&report);
        report.len()
    }
}

impl HidDevice for FakeDevice {
    fn send_feature(&self, data: &[u8]) -> Result<()> {
        self.queue.borrow_mut().clear();
        self.write(data)
    }
    fn get_feature(&self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.take(buf))
    }
    fn read(&self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let len = self.take(buf);
        if len == 0 {
            std::thread::sleep(timeout);
        }
        Ok(len)
    }
    fn write(&self, data: &[u8]) -> Result<()> {
        let replies = (self.script)(&self.info, data).context("cannot write")?;
        self.queue.borrow_mut().extend(replies);
        Ok(())
    }
    fn get_input(&self, _: &mut [u8]) -> Result<usize> {
        Ok(0)
    }
}

pub fn hid(vid: u16, pid: u16, usage: (u16, u16), sizes: (u16, u16, u16)) -> HidInfo {
    HidInfo {
        path: format!("{vid:04x}:{pid:04x}:{:04x}:{:04x}", usage.0, usage.1),
        vid,
        pid,
        bus: Bus::Usb,
        usage_page: usage.0,
        usage: usage.1,
        sizes: ReportSizes { input: sizes.0, output: sizes.1, feature: sizes.2 },
        ..Default::default()
    }
}

/// A report of `len` bytes that starts with `bytes`.
pub fn report(len: usize, bytes: &[u8]) -> Vec<u8> {
    let mut report = bytes.to_vec();
    report.resize(len, 0);
    report
}
