//! The way to the hardware on Windows: PawnIO with its signed modules, the locks that monitoring
//! programs share, and the notes that outlive this process.

use std::ffi::{CStr, c_void};
use std::io;
use std::mem::transmute;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use hub_core::branding::APP_NAME;
use widestring::{U16CStr, U16CString, u16cstr};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY, REG_OPTION_VOLATILE,
    RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW,
    RegSetValueExW,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};

use crate::control::{Bank, Controller, Journal};
use crate::cpu::{Maker, Processor, Registers};
use crate::{nct, nvidia};

/// Opens what this computer has. Looking changes no fan, except to give back what an earlier run
/// left behind.
pub fn open() -> Controller {
    let mut notes = Vec::new();
    let mut banks: Vec<Box<dyn Bank>> = Vec::new();
    let journal: Rc<dyn Journal> = Rc::new(VolatileKey);
    if PawnIo::get().is_none() {
        notes.push("PawnIO is not installed".into());
    } else {
        match processor() {
            Some(processor) => banks.push(Box::new(processor)),
            None => notes.push("The temperature of this processor cannot be read".into()),
        }
        let key = u16cstr!("HARDWARE\\DESCRIPTION\\System\\BIOS");
        let [maker, name] = [u16cstr!("BaseBoardManufacturer"), u16cstr!("BaseBoardProduct")]
            .map(|value| hardware(key, value).unwrap_or_default());
        let found = Lpc::new()
            .and_then(|ports| nct::detect(ports, (&maker, &name), journal.clone(), &mut notes));
        match found {
            Ok(Some(chip)) => banks.push(Box::new(chip)),
            Ok(None) => notes.push(format!("No known fan chip on {maker} {name}")),
            Err(error) => notes.push(format!("Fan chip: {error:#}")),
        }
    }
    match nvidia::cards(&journal) {
        Ok(cards) => banks.extend(cards.into_iter().map(|c| Box::new(c) as Box<dyn Bank>)),
        Err(error) => notes.push(format!("NVIDIA: {error:#}")),
    }
    Controller::new(banks, notes, Instant::now())
}

/// Whether PawnIO, the driver for the motherboard and the processor, is installed.
pub fn has_pawnio() -> bool {
    PawnIo::get().is_some()
}

/// A text that Windows keeps about the hardware.
fn hardware(key: &U16CStr, value: &U16CStr) -> Option<String> {
    let mut text = [0u16; 128];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the names end in zero, and `size` is that of the buffer.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let text = U16CStr::from_slice_truncate(&text).ok().filter(|_| result == ERROR_SUCCESS)?;
    Some(text.to_string().ok()?.trim().to_owned())
}

type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(
    HANDLE,
    *const u8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type Close = unsafe extern "system" fn(HANDLE) -> i32;

struct PawnIo {
    open: Open,
    load: Load,
    execute: Execute,
    close: Close,
}

impl PawnIo {
    /// Only from its folder under Program Files, where nobody else can write.
    fn get() -> Option<&'static Self> {
        static LIBRARY: OnceLock<Option<PawnIo>> = OnceLock::new();
        let load = || {
            let mut path = null_mut();
            // SAFETY: Windows allocates the text, which is freed once. The functions have these
            // types in PawnIOLib.h, and the library is never unloaded.
            unsafe {
                let result = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut path);
                let files = (result >= 0).then(|| U16CStr::from_ptr_str(path).to_ustring());
                CoTaskMemFree(path.cast());
                let mut file = files?;
                file.push_str("\\PawnIO\\PawnIOLib.dll");
                let file = U16CString::from_ustr(file).ok()?;
                let library =
                    LoadLibraryExW(file.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if library.is_null() {
                    return None;
                }
                let find = |name: &CStr| GetProcAddress(library, name.as_ptr().cast());
                Some(Self {
                    open: transmute::<unsafe extern "system" fn() -> isize, Open>(find(
                        c"pawnio_open",
                    )?),
                    load: transmute::<unsafe extern "system" fn() -> isize, Load>(find(
                        c"pawnio_load",
                    )?),
                    execute: transmute::<unsafe extern "system" fn() -> isize, Execute>(find(
                        c"pawnio_execute",
                    )?),
                    close: transmute::<unsafe extern "system" fn() -> isize, Close>(find(
                        c"pawnio_close",
                    )?),
                })
            }
        };
        LIBRARY.get_or_init(load).as_ref()
    }
}

/// One signed module, running inside Windows.
struct Module(HANDLE);

impl Module {
    fn load(blob: &[u8]) -> Result<Self> {
        let library = PawnIo::get().context("PawnIO is not installed")?;
        let mut handle = null_mut();
        // SAFETY: the pointers live during the calls. `Module` closes the handle once.
        unsafe {
            check((library.open)(&mut handle))?;
            let module = Self(handle);
            check((library.load)(handle, blob.as_ptr(), blob.len()))?;
            Ok(module)
        }
    }

    fn call<const N: usize>(&self, name: &CStr, input: &[u64]) -> Result<[u64; N]> {
        let library = PawnIo::get().context("PawnIO is not installed")?;
        let mut output = [0; N];
        let mut returned = 0;
        // SAFETY: the pointers live during the call, with these lengths.
        check(unsafe {
            (library.execute)(
                self.0,
                name.as_ptr().cast(),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                N,
                &mut returned,
            )
        })?;
        ensure!(returned >= N, "PawnIO returned too little");
        Ok(output)
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        if let Some(library) = PawnIo::get() {
            // SAFETY: open, and closed once.
            unsafe { (library.close)(self.0) };
        }
    }
}

fn check(result: i32) -> Result<()> {
    ensure!(result >= 0, "PawnIO refused with {result:08X}");
    Ok(())
}

/// A lock that monitoring programs agreed on. Every program may use it, whoever made it first.
struct SharedLock(HANDLE);

impl SharedLock {
    fn open(name: &U16CStr) -> Result<Self> {
        let mut descriptor = null_mut();
        // SAFETY: the texts end in zero. The descriptor is freed once, after its use.
        let handle = unsafe {
            let everyone = u16cstr!("D:(A;;GA;;;WD)");
            let made = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                everyone.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            );
            ensure!(made != 0, io::Error::last_os_error());
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let mut handle = CreateMutexW(&attributes, 0, name.as_ptr());
            LocalFree(descriptor);
            if handle.is_null() {
                handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
            }
            handle
        };
        ensure!(!handle.is_null(), io::Error::last_os_error());
        Ok(Self(handle))
    }

    /// Also when its last owner ended without giving it back.
    fn lock(&self, wait: Duration) -> bool {
        // SAFETY: the handle is open.
        let result = unsafe { WaitForSingleObject(self.0, wait.as_millis() as u32) };
        result == WAIT_OBJECT_0 || result == WAIT_ABANDONED
    }

    fn unlock(&self) {
        // SAFETY: the handle is open. Fails when this thread does not hold it.
        unsafe { ReleaseMutex(self.0) };
    }
}

impl Drop for SharedLock {
    fn drop(&mut self) {
        // SAFETY: open, and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

struct Lpc {
    module: Module,
    lock: SharedLock,
}

impl Lpc {
    fn new() -> Result<Self> {
        Ok(Self {
            module: Module::load(include_bytes!("../modules/LpcIO.bin"))?,
            lock: SharedLock::open(u16cstr!("Global\\Access_ISABUS.HTP.Method"))?,
        })
    }
}

impl nct::Ports for Lpc {
    fn reserve(&mut self, wait: Duration) -> bool {
        self.lock.lock(wait)
    }
    fn free(&mut self) {
        self.lock.unlock();
    }
    fn select(&mut self, slot: u8) -> Result<()> {
        self.module.call::<0>(c"ioctl_select_slot", &[slot.into()]).map(drop)
    }
    fn open_ranges(&mut self) -> Result<()> {
        self.module.call::<0>(c"ioctl_find_bars", &[]).map(drop)
    }
    fn read(&mut self, port: u16) -> Result<u8> {
        Ok(self.module.call::<1>(c"ioctl_pio_inb", &[port.into()])?[0] as u8)
    }
    fn write(&mut self, port: u16, value: u8) -> Result<()> {
        self.module.call::<0>(c"ioctl_pio_outb", &[port.into(), value.into()]).map(drop)
    }
}

/// Reads the processor through the module of its maker, which refuses every other one.
struct Reader {
    module: Module,
    function: &'static CStr,
    /// AMD answers through a register that all programs share.
    lock: Option<SharedLock>,
}

impl Registers for Reader {
    fn read(&mut self, register: u32) -> Option<u64> {
        if self.lock.as_ref().is_some_and(|lock| !lock.lock(Duration::from_millis(100))) {
            return None;
        }
        let answer = self.module.call::<1>(self.function, &[register.into()]);
        if let Some(lock) = &self.lock {
            lock.unlock();
        }
        answer.ok().map(|[value]| value)
    }
}

fn processor() -> Option<Processor<Reader>> {
    let key = u16cstr!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    let name = hardware(key, u16cstr!("ProcessorNameString")).unwrap_or_default();
    if let Ok(module) = Module::load(include_bytes!("../modules/AMDFamily17.bin")) {
        let lock = Some(SharedLock::open(u16cstr!("Global\\Access_PCI")).ok()?);
        let registers = Reader { module, function: c"ioctl_read_smn", lock };
        return Some(Processor { registers, maker: Maker::Amd, name });
    }
    let module = Module::load(include_bytes!("../modules/IntelMSR.bin")).ok()?;
    let registers = Reader { module, function: c"ioctl_read_msr", lock: None };
    Some(Processor { registers, maker: Maker::Intel, name })
}

/// Notes in a part of the registry that Windows forgets when the computer is turned off, exactly
/// when the fans forget too. Only administrators can write there.
struct VolatileKey;

impl VolatileKey {
    fn open() -> Result<Key> {
        let path = U16CString::from_str(format!("SOFTWARE\\{APP_NAME} Helper Fans"))?;
        let mut key = null_mut();
        // SAFETY: the path ends in zero, and `Key` closes the key once.
        let result = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            )
        };
        ensure!(result == ERROR_SUCCESS, io::Error::from_raw_os_error(result as i32));
        Ok(Key(key))
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: open, and closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Journal for VolatileKey {
    fn note(&self, id: &str, original: &[u8]) -> Result<()> {
        let (key, id) = (Self::open()?, U16CString::from_str(id)?);
        let size = original.len() as u32;
        // SAFETY: the name ends in zero, and `size` is that of the value.
        let result =
            unsafe { RegSetValueExW(key.0, id.as_ptr(), 0, REG_BINARY, original.as_ptr(), size) };
        ensure!(result == ERROR_SUCCESS, io::Error::from_raw_os_error(result as i32));
        Ok(())
    }

    fn noted(&self, id: &str) -> Option<Vec<u8>> {
        let (key, id) = (Self::open().ok()?, U16CString::from_str(id).ok()?);
        let mut value = vec![0u8; 16];
        let mut size = value.len() as u32;
        // SAFETY: the name ends in zero, and `size` is that of the buffer.
        let result = unsafe {
            RegGetValueW(
                key.0,
                null(),
                id.as_ptr(),
                RRF_RT_REG_BINARY,
                null_mut(),
                value.as_mut_ptr().cast::<c_void>(),
                &mut size,
            )
        };
        value.truncate(size as usize);
        (result == ERROR_SUCCESS).then_some(value)
    }

    fn forget(&self, id: &str) {
        if let (Ok(key), Ok(id)) = (Self::open(), U16CString::from_str(id)) {
            // SAFETY: the name ends in zero.
            unsafe { RegDeleteValueW(key.0, id.as_ptr()) };
        }
    }
}
