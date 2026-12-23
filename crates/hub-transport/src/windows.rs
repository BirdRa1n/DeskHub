//! What hidapi does not offer on Windows: presence of locked devices and change notifications.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};

use anyhow::{Result, bail};
use hub_core::{HidInfo, ReportSizes};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_NOTIFY_ACTION, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification, CR_BUFFER_SMALL, CR_SUCCESS,
    HCMNOTIFICATION,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    GUID_DEVINTERFACE_HID, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
    HidD_GetPreparsedData, HidP_GetCaps,
};

const ERROR_SHARING_VIOLATION: i32 = 32;
const SHARE_READ_WRITE: u32 = 3;

pub fn blocked(visible: &[HidInfo]) -> Vec<(u16, u16)> {
    let mut found: Vec<_> = interface_paths()
        .into_iter()
        .filter(|path| !visible.iter().any(|v| v.path.eq_ignore_ascii_case(path)))
        .filter(|path| is_locked(path))
        .filter_map(|path| ids(path.as_str()))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// Opens with no access rights: enough to ask what a device is, and it disturbs nobody.
fn open_for_query(path: &str) -> io::Result<File> {
    OpenOptions::new().access_mode(0).share_mode(SHARE_READ_WRITE).open(path)
}

/// Only an exclusive holder can refuse a query handle. Other failures mean something else: a
/// Bluetooth device that is off, for example, stays registered.
fn is_locked(path: &str) -> bool {
    open_for_query(path).is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// Reads the report lengths that Windows parsed when the device arrived. Sends nothing.
pub fn report_sizes(path: &str) -> Option<ReportSizes> {
    let file = open_for_query(path).ok()?;
    let mut caps = HIDP_CAPS::default();
    // SAFETY: the handle is open, and the parsed data is freed once, after its only use.
    let status = unsafe {
        let mut data = 0;
        if !HidD_GetPreparsedData(file.as_raw_handle(), &mut data) {
            return None;
        }
        let status = HidP_GetCaps(data, &mut caps);
        HidD_FreePreparsedData(data);
        status
    };
    (status == HIDP_STATUS_SUCCESS).then_some(ReportSizes {
        input: caps.InputReportByteLength,
        output: caps.OutputReportByteLength,
        feature: caps.FeatureReportByteLength,
    })
}

/// Reads the ids from a path such as `\\?\HID#VID_AA88&PID_8666#...`.
fn ids(path: &str) -> Option<(u16, u16)> {
    let path = path.to_ascii_uppercase();
    let id = |tag: &str| {
        let start = path.find(tag)? + tag.len();
        u16::from_str_radix(path.get(start..start + 4)?, 16).ok()
    };
    Some((id("VID_")?, id("PID_")?))
}

fn interface_paths() -> Vec<String> {
    // The list can grow between the two calls, so a short buffer is retried.
    for _ in 0..3 {
        let mut len = 0;
        // SAFETY: the pointers are valid for the call, and `len` matches the buffer.
        let (result, buffer) = unsafe {
            let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
            let guid = &GUID_DEVINTERFACE_HID;
            if CM_Get_Device_Interface_List_SizeW(&mut len, guid, null(), flags) != CR_SUCCESS {
                return Vec::new();
            }
            let mut buffer = vec![0u16; len as usize];
            let result =
                CM_Get_Device_Interface_ListW(guid, null(), buffer.as_mut_ptr(), len, flags);
            (result, buffer)
        };
        match result {
            CR_SUCCESS => {
                return buffer
                    .split(|c| *c == 0)
                    .filter(|path| !path.is_empty())
                    .map(String::from_utf16_lossy)
                    .collect();
            }
            CR_BUFFER_SMALL => {}
            _ => break,
        }
    }
    Vec::new()
}

type Notify = Box<dyn Fn() + Send + Sync>;

pub fn watch_changes(notify: Notify) -> Result<()> {
    let mut filter = CM_NOTIFY_FILTER {
        cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
        FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        ..Default::default()
    };
    filter.u.DeviceInterface.ClassGuid = GUID_DEVINTERFACE_HID;
    // Leaked on purpose: the registration lasts as long as the process.
    let context: &'static Notify = Box::leak(Box::new(notify));
    let mut handle: HCMNOTIFICATION = null_mut();
    // SAFETY: the filter is initialized and `context` is never freed.
    let result = unsafe {
        CM_Register_Notification(
            &filter,
            (context as *const Notify).cast(),
            Some(on_change),
            &mut handle,
        )
    };
    if result != CR_SUCCESS {
        bail!("cannot watch device changes (code {result})");
    }
    Ok(())
}

unsafe extern "system" fn on_change(
    _: HCMNOTIFICATION,
    context: *const c_void,
    _: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    // SAFETY: `context` is the leaked `Notify` registered above.
    let notify = unsafe { &*context.cast::<Notify>() };
    notify();
    0
}

#[cfg(test)]
mod tests {
    use super::ids;

    #[test]
    fn reads_ids_from_paths() {
        assert_eq!(ids(r"\\?\HID#VID_AA88&PID_8666#8&b6#{4d1e}"), Some((0xAA88, 0x8666)));
        assert_eq!(ids(r"\\?\hid#vid_1d57&pid_fa60&mi_02#9"), Some((0x1D57, 0xFA60)));
        // Bluetooth paths use another format; they are not listed as locked.
        assert_eq!(ids(r"\\?\HID#{00001124}_VID&0002054c_PID&05c4#9"), None);
        assert_eq!(ids("VID_12"), None);
    }
}
