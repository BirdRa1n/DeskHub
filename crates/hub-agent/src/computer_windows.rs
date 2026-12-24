//! Load, memory, graphics card and disks. Reads each time, and only when a client asks.

use std::ffi::{c_char, c_void};
use std::fs::{File, OpenOptions};
use std::mem::{size_of, transmute, zeroed};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use hub_core::{Unit, UnitKind};
use widestring::{U16CString, u16cstr};
use windows_sys::Win32::Foundation::{FILETIME, FreeLibrary, HMODULE};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, StorageDeviceProperty,
    StorageDeviceTemperatureProperty,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemFirmwareTable, GlobalMemoryStatusEx, MEMORYSTATUSEX, RSMB,
};
use windows_sys::Win32::System::Threading::GetSystemTimes;

const DRIVE_FIXED: u32 = 3;

pub fn units() -> Vec<Unit> {
    let mut units = vec![processor(), memory()];
    units.extend(graphics());
    units.extend(disks());
    units
}

fn processor() -> Unit {
    let mut text = [0u16; 128];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the names end in zero, and `size` is the one of the buffer in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            u16cstr!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").as_ptr(),
            u16cstr!("ProcessorNameString").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    let name = String::from_utf16_lossy(&text[..end]);
    let name = if status == 0 { name.trim() } else { "Processor" };
    Unit { percent: load(), ..Unit::new(UnitKind::Processor, name) }
}

/// Idle time and all time of the processor, since the computer started.
type Times = (u64, u64);

fn times() -> Option<Times> {
    // SAFETY: a FILETIME is two numbers.
    let [mut idle, mut kernel, mut user]: [FILETIME; 3] = unsafe { zeroed() };
    // SAFETY: the three live during the call.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // The time of the kernel includes the idle time.
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn busy(before: Times, now: Times) -> Option<u8> {
    let all = now.1.checked_sub(before.1).filter(|all| *all > 0)?;
    let idle = now.0.saturating_sub(before.0).min(all);
    Some(((all - idle) * 100 / all) as u8)
}

/// Since the last question. The first one has to wait a moment.
fn load() -> Option<u8> {
    static LAST: Mutex<Option<(Instant, Times)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    let before = match *last {
        Some((at, times)) if at.elapsed() < Duration::from_secs(15) => times,
        _ => {
            let before = times()?;
            thread::sleep(Duration::from_millis(200));
            before
        }
    };
    let now = times()?;
    *last = Some((Instant::now(), now));
    busy(before, now)
}

fn memory() -> Unit {
    let (name, megahertz) = modules(&firmware()).unwrap_or(("RAM".into(), None));
    let unit = Unit { megahertz, ..Unit::new(UnitKind::Memory, name) };
    // SAFETY: only numbers.
    let mut status: MEMORYSTATUSEX = unsafe { zeroed() };
    status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: the length says which structure it is.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return unit;
    }
    unit.holds(status.ullTotalPhys - status.ullAvailPhys, status.ullTotalPhys)
}

/// The SMBIOS table, as Windows keeps it since the start.
fn firmware() -> Vec<u8> {
    // SAFETY: without a buffer it only tells the size.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, null_mut(), 0) };
    let mut table = vec![0; size as usize];
    // SAFETY: the buffer has the size that goes with it.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, table.as_mut_ptr(), size) };
    table.resize(table.len().min(written as usize), 0);
    table
}

/// What the modules are, like "2 x 8 GB DDR4", and their speed. From the entries of type 17 in
/// the SMBIOS specification.
fn modules(table: &[u8]) -> Option<(String, Option<u32>)> {
    // Windows puts 8 bytes before the table.
    let mut rest = table.get(8..)?;
    let (mut sizes, mut kind, mut speed) = (Vec::new(), "", None);
    while let [entry, length, ..] = *rest {
        let body = rest.get(..usize::from(length).max(4))?;
        let word = |at: usize| Some(u16::from_le_bytes(body.get(at..at + 2)?.try_into().ok()?));
        if entry == 17 {
            let megabytes = match word(12) {
                Some(0x7FFF) => {
                    body.get(28..32).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
                }
                // The high bit is for modules counted in kilobytes, 0xFFFF for unknown.
                Some(size) if size < 0x8000 => size.into(),
                _ => 0,
            };
            if megabytes >= 1024 {
                sizes.push(megabytes / 1024);
                kind = match body.get(18) {
                    Some(0x18) => " DDR3",
                    Some(0x1A) => " DDR4",
                    Some(0x1E) => " LPDDR4",
                    Some(0x22) => " DDR5",
                    Some(0x23) => " LPDDR5",
                    _ => "",
                };
                speed = word(32).or(word(21)).filter(|s| (1..0xFFFF).contains(s)).map(u32::from);
            }
        }
        // Texts follow, and two zeros end them.
        let texts = &rest[body.len()..];
        let end = texts.windows(2).position(|w| w == [0, 0])?;
        rest = &texts[end + 2..];
        if entry == 127 {
            break;
        }
    }
    let first = *sizes.first()?;
    let name = if sizes.iter().all(|s| *s == first) {
        format!("{} x {first} GB{kind}", sizes.len())
    } else {
        let sizes: Vec<_> = sizes.iter().map(u32::to_string).collect();
        format!("{} GB{kind}", sizes.join(" + "))
    };
    Some((name, speed))
}

/// NVML, the public library of the driver of NVIDIA. Loaded only for one look, so that the card
/// can sleep and the agent stays small.
struct Nvml(HMODULE);

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: nothing of the library is used after this.
        unsafe { FreeLibrary(self.0) };
    }
}

type Card = *mut c_void;

/// Calls a function of NVML with these types. `None` when there is none or it refuses.
macro_rules! nvml {
    ($library:expr, $name:literal, ($($kind:ty),*), $($value:expr),*) => {{
        // SAFETY: the library is loaded and the name ends in zero.
        let function = unsafe { GetProcAddress($library.0, $name.as_ptr().cast()) };
        // SAFETY: NVIDIA documents the function with these types, and the pointers live during
        // the call.
        function.filter(|function| unsafe {
            let function = transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "C" fn($($kind),*) -> i32,
            >(*function);
            function($($value),*) == 0
        }).map(|_| ())
    }};
}

fn graphics() -> Vec<Unit> {
    // SAFETY: the name ends in zero, and only the folder of Windows is searched.
    let library = unsafe {
        LoadLibraryExW(u16cstr!("nvml.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    if library.is_null() {
        return Vec::new();
    }
    let library = Nvml(library);
    if nvml!(library, c"nvmlInit_v2", (),).is_none() {
        return Vec::new();
    }
    let mut count = 0;
    let _ = nvml!(library, c"nvmlDeviceGetCount_v2", (*mut u32), &mut count);
    let cards = (0..count).filter_map(|index| card(&library, index)).collect();
    let _ = nvml!(library, c"nvmlShutdown", (),);
    cards
}

fn card(library: &Nvml, index: u32) -> Option<Unit> {
    let mut card: Card = null_mut();
    nvml!(library, c"nvmlDeviceGetHandleByIndex_v2", (u32, *mut Card), index, &mut card)?;
    let mut text = [0u8; 96];
    let size = text.len() as u32;
    nvml!(
        library,
        c"nvmlDeviceGetName",
        (Card, *mut c_char, u32),
        card,
        text.as_mut_ptr().cast(),
        size
    )?;
    let name = String::from_utf8_lossy(text.split(|c| *c == 0).next()?).into_owned();
    let mut unit = Unit::new(UnitKind::Graphics, name);
    // All, free and used.
    let mut memory = [0u64; 3];
    unit.bytes =
        nvml!(library, c"nvmlDeviceGetMemoryInfo", (Card, *mut [u64; 3]), card, &mut memory)
            .map(|()| (memory[2], memory[0]));
    // Of the chip and of its memory.
    let mut busy = [0u32; 2];
    unit.percent =
        nvml!(library, c"nvmlDeviceGetUtilizationRates", (Card, *mut [u32; 2]), card, &mut busy)
            .map(|()| busy[0].min(100) as u8);
    let mut number = 0;
    // 0 is the chip, here and below.
    unit.celsius =
        nvml!(library, c"nvmlDeviceGetTemperature", (Card, u32, *mut u32), card, 0, &mut number)
            .and_then(|()| u8::try_from(number).ok());
    // 1 is where the card slows itself down.
    unit.limit = nvml!(
        library,
        c"nvmlDeviceGetTemperatureThreshold",
        (Card, u32, *mut u32),
        card,
        1,
        &mut number
    )
    .and_then(|()| u8::try_from(number).ok());
    unit.megahertz =
        nvml!(library, c"nvmlDeviceGetClockInfo", (Card, u32, *mut u32), card, 0, &mut number)
            .map(|()| number);
    unit.watts = nvml!(library, c"nvmlDeviceGetPowerUsage", (Card, *mut u32), card, &mut number)
        .map(|()| (number + 500) / 1000);
    Some(unit)
}

/// The disks with a letter.
fn disks() -> Vec<Unit> {
    // SAFETY: takes nothing and returns a number.
    let letters = unsafe { GetLogicalDrives() };
    let mut disks: Vec<(u32, Vec<String>, u64, u64)> = Vec::new();
    for letter in (0..26u8).filter(|n| letters & (1 << n) != 0).map(|n| char::from(b'A' + n)) {
        let root = U16CString::from_str_truncate(format!("{letter}:\\"));
        // SAFETY: the path ends in zero.
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let Some(number) = disk_number(letter) else { continue };
        let (mut all, mut free) = (0, 0);
        // SAFETY: the path ends in zero, and the numbers live during the call. When it fails they
        // stay zero.
        unsafe { GetDiskFreeSpaceExW(root.as_ptr(), null_mut(), &mut all, &mut free) };
        let at = disks.iter().position(|d| d.0 == number).unwrap_or_else(|| {
            disks.push((number, Vec::new(), 0, 0));
            disks.len() - 1
        });
        disks[at].1.push(format!("{letter}:"));
        disks[at].2 += all - free;
        disks[at].3 += all;
    }
    let unit = |(number, letters, used, all): (u32, Vec<String>, u64, u64)| {
        let disk = open(&format!(r"\\.\PhysicalDrive{number}"));
        let model = disk.as_ref().and_then(model).unwrap_or_default();
        let name = format!("{model} ({})", letters.join(" "));
        let (celsius, limit) = disk.as_ref().and_then(warmth).unwrap_or_default();
        Unit { celsius, limit, ..Unit::new(UnitKind::Disk, name.trim()).holds(used, all) }
    };
    disks.into_iter().map(unit).collect()
}

/// Without the right to read or write, which nobody needs an administrator for.
fn open(path: &str) -> Option<File> {
    OpenOptions::new().access_mode(0).open(path).ok()
}

/// The bytes that a disk answers. Both questions here only read.
fn ask<const N: usize>(disk: &File, code: u32, question: &[u8]) -> Option<[u8; N]> {
    let (mut answer, mut written) = ([0; N], 0);
    // SAFETY: both buffers go with their sizes, and the handle is open.
    let done = unsafe {
        DeviceIoControl(
            disk.as_raw_handle(),
            code,
            question.as_ptr().cast(),
            question.len() as u32,
            answer.as_mut_ptr().cast(),
            N as u32,
            &mut written,
            null_mut(),
        )
    };
    (done != 0).then_some(answer)
}

fn disk_number(letter: char) -> Option<u32> {
    // Its kind, its number and the partition.
    let answer: [u8; 12] =
        ask(&open(&format!(r"\\.\{letter}:"))?, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[])?;
    Some(u32::from_le_bytes(answer[4..8].try_into().unwrap()))
}

/// A STORAGE_PROPERTY_QUERY for one property.
fn property<const N: usize>(disk: &File, property: i32) -> Option<[u8; N]> {
    let mut question = [0; 12];
    question[..4].copy_from_slice(&property.to_le_bytes());
    ask(disk, IOCTL_STORAGE_QUERY_PROPERTY, &question)
}

fn model(disk: &File) -> Option<String> {
    // A STORAGE_DEVICE_DESCRIPTOR, which says at 16 where the name of the product is.
    let answer: [u8; 1024] = property(disk, StorageDeviceProperty)?;
    let at = u32::from_le_bytes(answer[16..20].try_into().unwrap()) as usize;
    let text = answer.get(at..).filter(|_| at > 0)?.split(|c| *c == 0).next()?;
    Some(String::from_utf8_lossy(text).trim().to_owned())
}

/// The temperature, and from where on it is too warm.
fn warmth(disk: &File) -> Option<(Option<u8>, Option<u8>)> {
    let answer: [u8; 512] = property(disk, StorageDeviceTemperatureProperty)?;
    Some(temperatures(&answer))
}

/// From a STORAGE_TEMPERATURE_DATA_DESCRIPTOR. Its first sensor is the one of the whole disk.
fn temperatures(answer: &[u8; 512]) -> (Option<u8>, Option<u8>) {
    let number = |at: usize| i16::from_le_bytes([answer[at], answer[at + 1]]);
    let likely = |celsius: i16| u8::try_from(celsius).ok().filter(|c| (1..=125).contains(c));
    let celsius = if number(12) > 0 { likely(number(26)) } else { None };
    (celsius, likely(number(10)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_is_what_was_not_idle() {
        assert_eq!(busy((100, 1000), (175, 1100)), Some(25));
        assert_eq!(busy((100, 1000), (100, 1000)), None);
        assert_eq!(busy((100, 1000), (300, 1100)), Some(0));
    }

    #[test]
    fn reads_the_modules() {
        let module = |megabytes: u16| {
            let mut entry = vec![0u8; 34];
            (entry[0], entry[1], entry[18]) = (17, 34, 0x1A);
            entry[12..14].copy_from_slice(&megabytes.to_le_bytes());
            entry[32..34].copy_from_slice(&3200u16.to_le_bytes());
            entry.extend(b"DIMM\0\0");
            entry
        };
        let end = vec![127, 4, 0, 0, 0, 0];
        let table = |parts: &[Vec<u8>]| [vec![0; 8], parts.concat(), end.clone()].concat();
        // An empty slot has no size.
        let same = table(&[module(8192), module(0), module(8192)]);
        assert_eq!(modules(&same), Some(("2 x 8 GB DDR4".into(), Some(3200))));
        let mixed = table(&[module(8192), module(16384)]);
        assert_eq!(modules(&mixed).unwrap().0, "8 + 16 GB DDR4");
        assert_eq!(modules(&table(&[])), None);
        assert_eq!(modules(&same[..40]), None);
        assert_eq!(modules(&[]), None);
    }

    #[test]
    fn reads_the_temperature_of_a_disk() {
        let mut answer = [0; 512];
        (answer[10], answer[12], answer[26]) = (90, 1, 44);
        assert_eq!(temperatures(&answer), (Some(44), Some(90)));
        answer[12] = 0;
        assert_eq!(temperatures(&answer).0, None);
    }
}
