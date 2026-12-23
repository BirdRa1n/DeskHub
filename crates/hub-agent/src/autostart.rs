//! Starts the agent with the user's session, through the Run key of the current user.

use std::env;
use std::io::{Error, Result};
use std::ptr::null_mut;

use hub_core::branding::APP_NAME;
use widestring::{U16CString, u16cstr};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};

const KEY: &widestring::U16CStr = u16cstr!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn name() -> U16CString {
    U16CString::from_str_truncate(APP_NAME)
}

/// The installer writes the same.
fn command() -> Result<U16CString> {
    let path = env::current_exe()?;
    Ok(U16CString::from_os_str_truncate(format!("\"{}\" --background", path.display())))
}

pub fn is_on() -> bool {
    let Ok(wanted) = command() else { return false };
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    // SAFETY: the strings end in zero and `size` is the size of `value` in bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY.as_ptr(),
            name().as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    result == ERROR_SUCCESS
        && U16CString::from_vec_truncate(value).to_string_lossy() == wanted.to_string_lossy()
}

pub fn set(on: bool) -> Result<()> {
    let command = command()?;
    let bytes = command.as_slice_with_nul().len() * 2;
    // SAFETY: the strings end in zero and `bytes` is the size of `command` with its zero.
    let result = unsafe {
        if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY.as_ptr(),
                name().as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                bytes as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY.as_ptr(), name().as_ptr())
        }
    };
    match result {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND if !on => Ok(()),
        error => Err(Error::from_raw_os_error(error as i32)),
    }
}
