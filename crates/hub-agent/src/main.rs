//! The resident process: owns the devices and the tray icon, and answers local clients.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "tray_windows.rs"]
mod shell;
#[cfg(not(windows))]
#[path = "headless.rs"]
mod shell;

#[cfg(windows)]
mod autostart;
mod borrowed;
#[cfg(any(windows, test))]
mod clicks;
#[cfg(windows)]
#[path = "computer_windows.rs"]
mod computer;
mod fans;
mod inside;
mod learn;
mod lights;
mod monitor;
mod programs;
mod store;
mod updates;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Result, bail};
use hub_core::Settings;
use hub_ipc::{Request, Response, Stream};

use monitor::Monitor;
use updates::Updates;

/// Lets the thread of a client that went away end.
const MAX_WAIT: Duration = Duration::from_secs(60);

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let open = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => true,
        ["--background"] => false,
        ["--quit"] => return stop(),
        _ => bail!("usage: hub-agent [--background | --quit]"),
    };
    let Some(listener) = hub_ipc::listen()? else {
        if open {
            shell::let_others_raise();
            hub_ipc::call(&Request::OpenWindow)?;
        }
        return Ok(());
    };
    let handle = shell::Handle::for_this_thread();
    if open {
        handle.open_window();
    }
    let monitor = Arc::new(Monitor::start()?);
    speak(&monitor.settings());
    let watcher = monitor.clone();
    shell::watch_lock(move |locked| watcher.set_locked(locked));
    let chosen = monitor.clone();
    shell::panel_when(move || chosen.settings().tray_panel);
    let last = monitor.clone();
    let updates = Updates::start(monitor.clone())?;
    let watcher = (monitor.clone(), updates.clone());
    shell::watch_sleep(move || {
        watcher.0.resumed();
        watcher.1.wake();
    });
    thread::spawn(move || {
        for stream in hub_ipc::incoming(&listener) {
            let (handle, monitor, updates) = (handle.clone(), monitor.clone(), updates.clone());
            // One thread per client, so a stuck one cannot block the others.
            thread::spawn(move || {
                if let Err(error) = serve(stream, &handle, &monitor, &updates) {
                    eprintln!("client error: {error:#}");
                }
            });
        }
    });
    let result = shell::run();
    last.release_fans();
    result
}

/// Takes over the language for the tray icon and the notifications.
fn speak(settings: &Settings) {
    settings.language(sys_locale::get_locale().as_deref()).set();
}

/// Ends the running agent, if any, and waits until its files are free.
fn stop() -> Result<()> {
    let Ok(Response::Status { pid, .. }) = hub_ipc::call(&Request::Status) else {
        return Ok(());
    };
    let ended = shell::watch_end(pid);
    hub_ipc::call(&Request::Shutdown)?;
    if !ended(Duration::from_secs(10)) {
        bail!("the agent did not end");
    }
    Ok(())
}

fn done(result: Result<(), String>) -> Response {
    result.map_or_else(Response::Error, |()| Response::Ok)
}

fn serve(
    mut stream: Stream,
    shell: &shell::Handle,
    monitor: &Monitor,
    updates: &Updates,
) -> Result<()> {
    let request = match hub_ipc::receive(&mut stream) {
        Ok(request) => request,
        Err(error) => return hub_ipc::send(&mut stream, &Response::Error(error.to_string())),
    };
    let response = match request {
        Request::Status => Response::Status {
            agent_version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
        },
        Request::Snapshot { after } => {
            let (revision, snapshot) = monitor.snapshot(after, MAX_WAIT);
            Response::Snapshot { revision, snapshot: snapshot.into() }
        }
        Request::Refresh => {
            monitor.refresh();
            Response::Ok
        }
        Request::History { id } => Response::History(monitor.history(&id)),
        Request::SetAlert { id, rule } => {
            monitor.set_alert(id, rule);
            Response::Ok
        }
        Request::SetLighting { id, lighting } => done(monitor.set_lighting(id, lighting)),
        Request::SetShared { lighting } => {
            monitor.set_shared(lighting);
            Response::Ok
        }
        Request::SetPlace { id, place } => {
            monitor.set_place(id, place);
            Response::Ok
        }
        Request::SaveProfile { name } => done(monitor.save_profile(&name)),
        Request::ApplyProfile { name } => done(monitor.apply_profile(&name)),
        Request::DeleteProfile { name } => {
            monitor.delete_profile(&name);
            Response::Ok
        }
        Request::Fans => {
            let (helper, report, rules) = monitor.fans();
            Response::Fans { helper, report, rules }
        }
        Request::Computer => Response::Computer(monitor.computer()),
        Request::SetFan { id, mode } => done(monitor.set_fan(id, mode)),
        Request::SetSettings(settings) => {
            monitor.set_settings(settings);
            speak(&settings);
            shell.translate_menu();
            updates.wake();
            Response::Ok
        }
        Request::SetBorrowed { products, on } => {
            monitor.set_borrowed(products, on);
            Response::Ok
        }
        Request::Startup => Response::Startup(shell::startup()),
        Request::SetStartup { on } => done(shell.set_startup(on)),
        Request::LookForUpdate => {
            updates.look();
            Response::Ok
        }
        Request::InstallUpdate => {
            updates.install();
            Response::Ok
        }
        Request::OpenWindow => {
            shell.open_window();
            Response::Ok
        }
        Request::Shutdown => {
            hub_ipc::send(&mut stream, &Response::Ok)?;
            shell.quit();
            return Ok(());
        }
    };
    hub_ipc::send(&mut stream, &response)
}
