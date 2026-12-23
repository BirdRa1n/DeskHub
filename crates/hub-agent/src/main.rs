//! The resident process: owns the devices and the tray icon, and answers local clients.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "tray_windows.rs"]
mod shell;
#[cfg(not(windows))]
#[path = "headless.rs"]
mod shell;

use std::thread;

use anyhow::Result;
use hub_core::summarize;
use hub_ipc::{Request, Response, Stream};
use hub_transport::{HidApiTransport, HidTransport};

fn main() -> Result<()> {
    let Some(listener) = hub_ipc::listen()? else {
        eprintln!("the agent is already running");
        return Ok(());
    };
    let quitter = shell::Quitter::for_this_thread();
    thread::spawn(move || {
        for stream in hub_ipc::incoming(&listener) {
            let quitter = quitter.clone();
            // One thread per client, so a stuck one cannot block the others.
            thread::spawn(move || {
                if let Err(error) = serve(stream, &quitter) {
                    eprintln!("client error: {error:#}");
                }
            });
        }
    });
    shell::run()
}

fn serve(mut stream: Stream, quitter: &shell::Quitter) -> Result<()> {
    let request = match hub_ipc::receive(&mut stream) {
        Ok(request) => request,
        Err(error) => return hub_ipc::send(&mut stream, &Response::Error(error.to_string())),
    };
    let response = match request {
        Request::Status => Response::Status {
            agent_version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
        },
        Request::ListDevices => match HidApiTransport::new().and_then(|mut t| t.enumerate()) {
            Ok(infos) => Response::Devices(summarize(&infos)),
            Err(error) => Response::Error(format!("{error:#}")),
        },
        Request::Shutdown => {
            hub_ipc::send(&mut stream, &Response::Ok)?;
            quitter.quit();
            return Ok(());
        }
    };
    hub_ipc::send(&mut stream, &response)
}
