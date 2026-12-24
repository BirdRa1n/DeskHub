//! Installs and removes the service, after the question of Windows.
//!
//! The service runs with all rights, so it never runs from the folder of the app, which any
//! program of the user can write to: it gets its own copy under Program Files.

use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;
use std::{fmt, fs, io, thread};

use anyhow::{Context, Result, bail, ensure};
use hub_core::branding::APP_NAME;
use widestring::{U16CStr, U16CString, u16cstr};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_SERVICE_DOES_NOT_EXIST, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE,
    SC_MANAGER_ALL_ACCESS, SERVICE_ALL_ACCESS, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONTROL_STOP, SERVICE_DEMAND_START,
    SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW, SERVICE_STATUS,
    SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, SetServiceObjectSecurity,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, IsUserAnAdmin, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};

/// Signed programs for PawnIO, which it runs inside Windows. Published by its author under the
/// LGPL-2.1, and copied from OpenRGB.
const MODULES: [(&str, &[u8]); 4] = [
    (
        "SmbusI801.bin",
        include_bytes!("../../hub-openrgb/vendor/dependencies/PawnIO/modules/SmbusI801.bin"),
    ),
    (
        "SmbusIntelSkylakeIMC.bin",
        include_bytes!(
            "../../hub-openrgb/vendor/dependencies/PawnIO/modules/SmbusIntelSkylakeIMC.bin"
        ),
    ),
    (
        "SmbusNCT6793.bin",
        include_bytes!("../../hub-openrgb/vendor/dependencies/PawnIO/modules/SmbusNCT6793.bin"),
    ),
    (
        "SmbusPIIX4.bin",
        include_bytes!("../../hub-openrgb/vendor/dependencies/PawnIO/modules/SmbusPIIX4.bin"),
    ),
];
const EXE: &str = "hub-helper.exe";

/// The user answered no.
#[derive(Debug)]
pub struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not allowed by the user")
    }
}

impl std::error::Error for Refused {}

pub fn change(install: bool) -> Result<()> {
    // SAFETY: takes nothing.
    if unsafe { IsUserAnAdmin() } == 0 {
        return elevate(if install { "--install" } else { "--uninstall" });
    }
    let folder = folder()?;
    let manager = Handle::check(
        // SAFETY: both names may be null.
        unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS) },
    )?;
    let name = U16CString::from_str(hub_ipc::helper::name())?;
    // SAFETY: the manager is open, and the name ends in zero.
    let known =
        Handle::check(unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_ALL_ACCESS) });
    let known = match known {
        Ok(service) => Some(service),
        Err(error) if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => None,
        Err(error) => return Err(error.into()),
    };
    if let Some(service) = &known {
        stop(service)?;
    }
    if !install {
        if let Some(service) = &known {
            // SAFETY: the service is open.
            check(unsafe { DeleteService(service.0) })?;
        }
        return remove(&folder);
    }
    fs::create_dir_all(&folder)?;
    let exe = folder.join(EXE);
    // The process can live a little longer than its service.
    retry(|| fs::copy(std::env::current_exe()?, &exe).map(drop))
        .with_context(|| exe.display().to_string())?;
    for (name, bytes) in MODULES {
        fs::write(folder.join(name), bytes)?;
    }
    let service = match known {
        Some(service) => service,
        None => create(&manager, &name, &exe)?,
    };
    describe(&service)?;
    allow_start(&service)
}

/// Runs this program again with the rights of an administrator.
fn elevate(argument: &str) -> Result<()> {
    let exe = U16CString::from_os_str(std::env::current_exe()?)?;
    let argument = U16CString::from_str(argument)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: u16cstr!("runas").as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: argument.as_ptr(),
        ..Default::default()
    };
    let mut code = 0;
    // SAFETY: the texts end in zero and live during the call, and the process is closed once.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                return Err(Refused.into());
            }
            return Err(error).context("cannot ask for the rights of an administrator");
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
    }
    ensure!(code == 0, "the change failed with code {code}");
    Ok(())
}

/// From Windows and not from the environment, which the user can change.
fn folder() -> Result<PathBuf> {
    let mut path = null_mut();
    // SAFETY: Windows allocates the text, which is freed once.
    let files = unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut path);
        let files = (result >= 0).then(|| U16CStr::from_ptr_str(path).to_os_string());
        CoTaskMemFree(path.cast());
        files
    };
    let files = files.context("Windows does not tell where programs go")?;
    Ok(Path::new(&files).join(format!("{APP_NAME} Helper")))
}

/// Only what `change` put there.
fn remove(folder: &Path) -> Result<()> {
    for file in MODULES.iter().map(|(name, _)| *name).chain([EXE]) {
        let path = folder.join(file);
        retry(|| match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        })
        .with_context(|| path.display().to_string())?;
    }
    // Stays if there is something else in it.
    let _ = fs::remove_dir(folder);
    Ok(())
}

fn retry(action: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        if action().is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    action()
}

struct Handle(SC_HANDLE);

impl Handle {
    fn check(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: open, and closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn stop(service: &Handle) -> Result<()> {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the service is open, and the status lives during the calls.
    unsafe {
        // Fails when it does not run.
        ControlService(service.0, SERVICE_CONTROL_STOP, &mut status);
        for _ in 0..60 {
            check(QueryServiceStatus(service.0, &mut status))?;
            if status.dwCurrentState == SERVICE_STOPPED {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
    bail!("the helper does not stop")
}

fn create(manager: &Handle, name: &U16CStr, exe: &Path) -> Result<Handle> {
    let title = U16CString::from_str(format!("{APP_NAME} Helper"))?;
    // In quotes, because the path has spaces.
    let command = U16CString::from_str(format!("\"{}\" --service", exe.display()))?;
    // SAFETY: every text ends in zero and lives during the calls. Without an account the service
    // runs as the system, which PawnIO asks for.
    unsafe {
        Ok(Handle::check(CreateServiceW(
            manager.0,
            name.as_ptr(),
            title.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_DEMAND_START,
            SERVICE_ERROR_NORMAL,
            command.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        ))?)
    }
}

/// Also what Windows does when the service ends without saying so: it starts it again at once,
/// and the new run gives back the fans that the old one had.
fn describe(service: &Handle) -> Result<()> {
    let text = format!(
        "Lights and fans inside the computer for {APP_NAME}. Runs only while it is needed."
    );
    let mut text = U16CString::from_str(text)?.into_vec_with_nul();
    let description = SERVICE_DESCRIPTIONW { lpDescription: text.as_mut_ptr() };
    let mut actions =
        [0, 1000, 5000].map(|delay| SC_ACTION { Type: SC_ACTION_RESTART, Delay: delay });
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 3600,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    // SAFETY: the service is open, and both structures and what they point to live during the calls.
    unsafe {
        check(ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DESCRIPTION,
            (&raw const description).cast(),
        ))?;
        check(ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            (&raw const failure).cast(),
        ))?;
    }
    Ok(())
}

/// Lets the users of this computer start the service and see whether it runs, and nothing else.
/// Windows and administrators keep every right.
fn allow_start(service: &Handle) -> Result<()> {
    let rights = u16cstr!(
        "D:(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;LCRP;;;IU)"
    );
    let mut descriptor = null_mut();
    // SAFETY: the text ends in zero. Windows allocates the descriptor, which is freed once.
    unsafe {
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rights.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
        let result =
            check(SetServiceObjectSecurity(service.0, DACL_SECURITY_INFORMATION, descriptor));
        LocalFree(descriptor);
        Ok(result?)
    }
}
