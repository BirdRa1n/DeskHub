//! The lights and fans inside the computer, through the helper. See `hub_ipc::helper`.

use anyhow::Result;
use hub_core::{FanReport, FanRule, HelperState, Lighting, Part};

/// Finds out what is there and reports it, possibly more than once.
#[cfg(not(windows))]
pub fn look(report: &dyn Fn(HelperState, Vec<Part>)) {
    report(HelperState::Unavailable, Vec::new());
}

#[cfg(not(windows))]
pub fn apply(_: &str, _: &Lighting) -> Result<()> {
    anyhow::bail!("not available on this system yet")
}

#[cfg(not(windows))]
pub fn fans(_: Option<&[FanRule]>) -> (HelperState, FanReport) {
    (HelperState::Unavailable, FanReport::default())
}

#[cfg(not(windows))]
pub fn release_fans() {}

#[cfg(windows)]
pub use windows::{apply, fans, look, release_fans};

#[cfg(windows)]
mod windows {
    use std::ptr::null;
    use std::time::Duration;
    use std::{io, thread};

    use anyhow::{Context, bail};
    use hub_ipc::helper::{self, Request, Response};
    use widestring::U16CString;
    use windows_sys::Win32::Foundation::{
        ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    };
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_HANDLE, SC_MANAGER_CONNECT,
        SERVICE_START, StartServiceW,
    };

    use super::*;
    use crate::programs;

    pub fn look(report: &dyn Fn(HelperState, Vec<Part>)) {
        if let Some(state) = missing() {
            return report(state, Vec::new());
        }
        // Looking already uses the bus that the other program uses.
        if let Some(name) = programs::rival(&[]) {
            return report(HelperState::InUse(name), Vec::new());
        }
        report(HelperState::Looking, Vec::new());
        match call(&Request::Parts) {
            Ok(Response::Parts { parts, pawnio }) => report(HelperState::On { pawnio }, parts),
            Ok(other) => report(HelperState::Failed(format!("{other:?}")), Vec::new()),
            Err(error) => {
                eprintln!("the helper: {error:#}");
                report(failure(&error), Vec::new());
            }
        }
    }

    /// Replaces the rules for the fans, if there are any given, and reads them all.
    pub fn fans(rules: Option<&[FanRule]>) -> (HelperState, FanReport) {
        if let Some(state) = missing() {
            return (state, FanReport::default());
        }
        let request = rules.map_or(Request::Fans, |rules| Request::Control(rules.into()));
        match call(&request) {
            Ok(Response::Fans { report, pawnio }) => (HelperState::On { pawnio }, report),
            Ok(other) => (HelperState::Failed(format!("{other:?}")), FanReport::default()),
            Err(error) => (failure(&error), FanReport::default()),
        }
    }

    /// Does not start the helper: without it no fan is controlled.
    pub fn release_fans() {
        if let Err(error) = helper::call(&Request::Control(Vec::new())) {
            eprintln!("fans: {error:#}");
        }
    }

    /// Why the helper cannot even be started.
    fn missing() -> Option<HelperState> {
        let error = Service::open().err()?;
        if error.raw_os_error() != Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
            return Some(HelperState::Failed(error.to_string()));
        }
        let shipped = std::env::current_exe().map(|exe| exe.with_file_name("hub-helper.exe"));
        let there = shipped.is_ok_and(|path| path.exists());
        Some(if there { HelperState::Off } else { HelperState::Unavailable })
    }

    fn failure(error: &anyhow::Error) -> HelperState {
        match is_outdated(error) {
            true => HelperState::Outdated,
            false => HelperState::Failed(format!("{error:#}")),
        }
    }

    /// It speaks another version of the protocol.
    fn is_outdated(error: &anyhow::Error) -> bool {
        error.is::<hub_ipc::WrongVersion>()
    }

    pub fn apply(id: &str, lighting: &Lighting) -> Result<()> {
        call(&Request::Apply { id: id.into(), lighting: *lighting }).map(drop)
    }

    /// Starts the helper when it does not run. It ends by itself after a while.
    fn call(request: &Request) -> Result<Response> {
        let answer = match helper::call(request) {
            Ok(answer) => answer,
            Err(error) if is_outdated(&error) => return Err(error),
            // Also when it was reached, as it may just have been ending.
            Err(_) => {
                Service::open()?.start().context("the helper does not start")?;
                let mut tries = 0;
                loop {
                    match helper::call(request) {
                        Ok(answer) => break answer,
                        Err(error) if tries == 40 || is_outdated(&error) => return Err(error),
                        Err(_) => {
                            tries += 1;
                            thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            }
        };
        match answer {
            Response::Error(error) => bail!(error),
            answer => Ok(answer),
        }
    }

    struct Service(SC_HANDLE);

    impl Service {
        fn open() -> io::Result<Self> {
            let name = U16CString::from_str(helper::name()).map_err(io::Error::other)?;
            // SAFETY: the name ends in zero, the manager is closed once, and it is not needed to
            // keep the service open.
            unsafe {
                let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
                if manager.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let service = OpenServiceW(manager, name.as_ptr(), SERVICE_START);
                let error = io::Error::last_os_error();
                CloseServiceHandle(manager);
                if service.is_null() { Err(error) } else { Ok(Self(service)) }
            }
        }

        fn start(&self) -> io::Result<()> {
            // SAFETY: the service is open and takes no arguments.
            if unsafe { StartServiceW(self.0, 0, null()) } != 0 {
                return Ok(());
            }
            match io::Error::last_os_error() {
                e if e.raw_os_error() == Some(ERROR_SERVICE_ALREADY_RUNNING as i32) => Ok(()),
                error => Err(error),
            }
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            // SAFETY: open, and closed once.
            unsafe { CloseServiceHandle(self.0) };
        }
    }
}
