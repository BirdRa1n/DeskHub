//! Fans and temperature of NVIDIA cards, through NVML, the public library of their driver. The
//! driver knows the card and its limits, and nothing here reaches its chips directly.
//! Written from NVIDIA's documentation of `nvml.h`.

use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;
use std::ptr::null_mut;
use std::rc::Rc;

use anyhow::{Result, ensure};
use widestring::u16cstr;
use windows_sys::Win32::Foundation::{FARPROC, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use crate::control::{Bank, FanInfo, Journal, SensorInfo, Speed};

/// Cards slow themselves down from about here.
const LIMIT: u8 = 85;
const MINIMUM: u8 = 30;
/// `nvmlFanControlPolicy_t`: the driver decides.
const AUTOMATIC: u32 = 0;
const MANUAL: u32 = 1;

type Device = *mut c_void;
type Status = i32;

struct Library(HMODULE);

macro_rules! call {
    ($library:expr, $name:literal, ($($kind:ty),*), $($value:expr),*) => {{
        // SAFETY: NVML declares the function with these types. The pointers live during the call.
        match unsafe { $library.find($name) } {
            Some(function) => unsafe {
                let function = transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "C" fn($($kind),*) -> Status,
                >(function);
                answer(function($($value),*))
            },
            None => Err(anyhow::anyhow!("the driver is too old for this")),
        }
    }};
}

fn answer(status: Status) -> Result<()> {
    ensure!(status == 0, "the driver refused with {status}");
    Ok(())
}

impl Library {
    /// SAFETY: always safe, as the library is never unloaded before `self` is gone.
    unsafe fn find(&self, name: &CStr) -> FARPROC {
        // SAFETY: the library is loaded and the name ends in zero.
        unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = call!(self, c"nvmlShutdown", (),);
    }
}

/// `nvmlFanSpeedInfo_t`.
#[repr(C)]
struct FanSpeedInfo {
    version: u32,
    fan: u32,
    rpm: u32,
}

pub struct Card {
    library: Rc<Library>,
    journal: Rc<dyn Journal>,
    device: Device,
    id: String,
    name: String,
    fans: u32,
    /// Allowed by the driver, in percent. `None` when it does not let the speed be changed.
    range: Option<(u32, u32)>,
    asked: Vec<Option<u32>>,
}

/// None without the driver of NVIDIA.
pub fn cards(journal: &Rc<dyn Journal>) -> Result<Vec<Card>> {
    // SAFETY: the name ends in zero, and only the folder of Windows is searched.
    let library = unsafe {
        LoadLibraryExW(u16cstr!("nvml.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    if library.is_null() {
        return Ok(Vec::new());
    }
    let library = Rc::new(Library(library));
    call!(library, c"nvmlInit_v2", (),)?;
    let mut count = 0;
    call!(library, c"nvmlDeviceGetCount_v2", (*mut u32), &mut count)?;
    let mut cards: Vec<Card> = Vec::new();
    for index in 0..count {
        let mut device = null_mut();
        call!(library, c"nvmlDeviceGetHandleByIndex_v2", (u32, *mut Device), index, &mut device)?;
        let mut card = Card::new(library.clone(), journal.clone(), device)?;
        let same = cards.iter().filter(|c| c.name == card.name).count();
        if same > 0 {
            card.id = format!("{}-{}", card.id, same + 1);
        }
        cards.push(card);
    }
    Ok(cards)
}

impl Card {
    fn new(library: Rc<Library>, journal: Rc<dyn Journal>, device: Device) -> Result<Self> {
        let mut text = [0 as c_char; 96];
        call!(
            library,
            c"nvmlDeviceGetName",
            (Device, *mut c_char, u32),
            device,
            text.as_mut_ptr(),
            text.len() as u32
        )?;
        // SAFETY: the buffer was all zeros, and the driver keeps the last one.
        let name = unsafe { CStr::from_ptr(text.as_ptr()) }.to_string_lossy();
        let name = name.trim_start_matches("NVIDIA ").to_owned();
        let (mut fans, mut low, mut high) = (0, 0, 0);
        // Cards without fans refuse.
        let _ = call!(library, c"nvmlDeviceGetNumFans", (Device, *mut u32), device, &mut fans);
        let range = call!(
            library,
            c"nvmlDeviceGetMinMaxFanSpeed",
            (Device, *mut u32, *mut u32),
            device,
            &mut low,
            &mut high
        );
        Ok(Self {
            library,
            journal,
            device,
            id: name.to_lowercase().replace(' ', "-"),
            name,
            fans,
            range: range.ok().map(|()| (low, high)).filter(|(low, high)| low < high),
            asked: vec![None; fans as usize],
        })
    }

    fn fan_id(&self, fan: usize) -> String {
        format!("{}:{}", self.id, fan + 1)
    }

    fn policy(&self, fan: usize) -> Result<u32> {
        let mut policy = 0;
        call!(
            self.library,
            c"nvmlDeviceGetFanControlPolicy_v2",
            (Device, u32, *mut u32),
            self.device,
            fan as u32,
            &mut policy
        )?;
        Ok(policy)
    }
}

impl Bank for Card {
    fn fans(&self) -> Vec<FanInfo> {
        let fan = |at| FanInfo {
            id: self.fan_id(at),
            name: format!("Graphics card fan {}", at + 1),
            minimum: self.range.map_or(MINIMUM, |(low, _)| MINIMUM.max(low.min(100) as u8)),
            guard: self.id.clone(),
            writable: self.range.is_some(),
        };
        (0..self.fans as usize).map(fan).collect()
    }

    fn sensors(&self) -> Vec<SensorInfo> {
        vec![SensorInfo { id: self.id.clone(), name: self.name.clone(), limit: Some(LIMIT) }]
    }

    fn celsius(&mut self, _: usize) -> Option<f32> {
        let mut celsius = 0;
        call!(
            self.library,
            c"nvmlDeviceGetTemperature",
            (Device, u32, *mut u32),
            self.device,
            0, // the chip
            &mut celsius
        )
        .ok()?;
        (1..=125).contains(&celsius).then_some(celsius as f32)
    }

    fn speed(&mut self, fan: usize) -> Result<Speed> {
        let mut percent = 0;
        call!(
            self.library,
            c"nvmlDeviceGetFanSpeed_v2",
            (Device, u32, *mut u32),
            self.device,
            fan as u32,
            &mut percent
        )?;
        let version = size_of::<FanSpeedInfo>() as u32 | 1 << 24;
        let mut info = FanSpeedInfo { version, fan: fan as u32, rpm: 0 };
        let rpm = call!(
            self.library,
            c"nvmlDeviceGetFanSpeedRPM",
            (Device, *mut FanSpeedInfo),
            self.device,
            &mut info
        );
        Ok(Speed { rpm: rpm.ok().map(|()| info.rpm), percent: Some(percent.min(100) as u8) })
    }

    fn set(&mut self, fan: usize, percent: u8) -> Result<()> {
        let Some((low, high)) = self.range else { anyhow::bail!("this fan is only read") };
        if self.asked[fan].is_none() {
            ensure!(self.policy(fan)? == AUTOMATIC, "another program controls this fan");
            self.journal.note(&self.fan_id(fan), &[])?;
        }
        let percent = u32::from(percent).clamp(low, high);
        self.asked[fan] = Some(percent);
        call!(
            self.library,
            c"nvmlDeviceSetFanSpeed_v2",
            (Device, u32, u32),
            self.device,
            fan as u32,
            percent
        )
    }

    fn holds(&mut self, fan: usize) -> Result<bool> {
        let mut target = 0;
        call!(
            self.library,
            c"nvmlDeviceGetTargetFanSpeed",
            (Device, u32, *mut u32),
            self.device,
            fan as u32,
            &mut target
        )?;
        Ok(self.policy(fan)? == MANUAL && self.asked[fan] == Some(target))
    }

    fn release(&mut self, fan: usize) -> Result<()> {
        if self.asked[fan].is_none() {
            return Ok(());
        }
        call!(
            self.library,
            c"nvmlDeviceSetDefaultFanSpeed_v2",
            (Device, u32),
            self.device,
            fan as u32
        )?;
        ensure!(self.policy(fan)? == AUTOMATIC, "the driver did not take the fan back");
        self.asked[fan] = None;
        self.journal.forget(&self.fan_id(fan));
        Ok(())
    }

    fn recover(&mut self) -> Result<()> {
        for fan in 0..self.fans as usize {
            if self.journal.noted(&self.fan_id(fan)).is_some() {
                self.asked[fan] = Some(0);
                self.release(fan)?;
            }
        }
        Ok(())
    }
}
