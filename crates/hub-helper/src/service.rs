//! The side of Windows: a service that starts on demand.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};
use widestring::U16CString;
use windows_sys::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_POWEREVENT, SERVICE_ACCEPT_SHUTDOWN,
    SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_POWEREVENT,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PBT_APMSUSPEND;

use crate::fans::{self, Fans};
use crate::serve::{self, Job};

static STOP: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
static FANS: OnceLock<Fans> = OnceLock::new();

/// Called by Windows only, with the arguments that `install` sets.
pub fn run() -> Result<()> {
    let mut name = U16CString::from_str(hub_ipc::helper::name())?.into_vec_with_nul();
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    // SAFETY: the table ends with an empty entry and lives during the call.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error()).context("this is started by Windows");
    }
    Ok(())
}

unsafe extern "system" fn main(_: u32, _: *mut *mut u16) {
    let Ok(name) = U16CString::from_str(hub_ipc::helper::name()) else { return };
    let (jobs, inbox) = mpsc::channel();
    let _ = STOP.set(Mutex::new(jobs.clone()));
    // SAFETY: the name ends in zero, and the handler takes no data.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), null()) };
    let report = |state, error| {
        let accepts = SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_POWEREVENT;
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING { accepts } else { 0 },
            dwWin32ExitCode: error,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: 3000,
        };
        // SAFETY: the status lives during the call. The handle needs no closing.
        unsafe { SetServiceStatus(handle, &status) };
    };
    report(SERVICE_START_PENDING, NO_ERROR);
    // Clients can connect as soon as it runs.
    let fans = FANS.get_or_init(fans::start);
    if let Err(error) = serve::accept(jobs, fans.clone()) {
        eprintln!("{error:#}");
        return report(SERVICE_STOPPED, 1);
    }
    report(SERVICE_RUNNING, NO_ERROR);
    serve::work(&inbox, fans);
    if !fans.stop() {
        // Windows starts it again, and that run gives the fans back.
        std::process::abort();
    }
    report(SERVICE_STOPPED, NO_ERROR);
}

unsafe extern "system" fn control(code: u32, event: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            if let Some(jobs) = STOP.get() {
                let _ = jobs.lock().unwrap().send(Job::Stop);
            }
            NO_ERROR
        }
        // Windows waits for the answer before it sleeps.
        SERVICE_CONTROL_POWEREVENT => {
            if event == PBT_APMSUSPEND
                && let Some(fans) = FANS.get()
            {
                fans.sleep();
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}
