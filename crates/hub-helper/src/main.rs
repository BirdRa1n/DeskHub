//! Reaches the lights and fans inside the computer, for which Windows asks for an administrator.
//! It is an optional service: the agent starts it when it needs it, and it ends when it is not
//! used.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod fans;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod serve;
#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    // Before anything else is loaded: only from Windows itself, never from the current folder or
    // from one in PATH.
    // SAFETY: takes no pointers.
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{
            LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
        };
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let argument = std::env::args().nth(1);
    let result = match argument.as_deref() {
        Some("--service") => service::run(),
        Some("--install") => install::change(true),
        Some("--uninstall") => install::change(false),
        _ => Err(anyhow::anyhow!("usage: hub-helper --install | --uninstall")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            // Nothing went wrong when the user said no.
            let refused = error.downcast_ref::<install::Refused>().is_some();
            ExitCode::from(if refused { 2 } else { 1 })
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The helper is only needed on Windows so far.");
}
