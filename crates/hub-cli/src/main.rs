use std::time::Duration;

use anyhow::{Result, bail};
use hub_core::{BatteryReading, summarize};
use hub_drivers::{rongyuan, xenta};
use hub_ipc::{Request, Response};
use hub_transport::{HidApiTransport, HidTransport};

const USAGE: &str = "usage: hub-cli <command>
  list       every HID device, read directly
  battery    battery of the supported devices, read directly
  status     version and process id of the running agent
  devices    devices as seen by the running agent
  shutdown   stop the running agent";

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("list") => list(),
        Some("battery") => battery(),
        Some("status") => agent(&Request::Status),
        Some("devices") => agent(&Request::ListDevices),
        Some("shutdown") => agent(&Request::Shutdown),
        _ => bail!("{USAGE}"),
    }
}

fn list() -> Result<()> {
    let infos = HidApiTransport::new()?.enumerate()?;
    for device in summarize(&infos) {
        println!("{:04X}:{:04X} {}", device.vid, device.pid, device.name);
        for info in infos.iter().filter(|i| (i.vid, i.pid) == (device.vid, device.pid)) {
            println!(
                "  interface {:2}  usage {:04X}:{:04X}",
                info.interface, info.usage_page, info.usage
            );
        }
    }
    Ok(())
}

fn battery() -> Result<()> {
    let mut transport = HidApiTransport::new()?;
    for info in transport.enumerate()? {
        // One device failing must not hide the others.
        if xenta::matches(&info) {
            match transport.open(&info).and_then(|d| xenta::read(&*d, Duration::from_secs(8))) {
                Ok((frame, reading)) => {
                    let model = match frame {
                        Some(f) => {
                            f.model_name().map_or(format!("model {:02X}", f.model), Into::into)
                        }
                        None => "mouse".into(),
                    };
                    print_reading(&model, reading);
                }
                Err(error) => println!("{}: {error:#}", info.product),
            }
        } else if rongyuan::matches(&info) {
            match transport.open(&info).and_then(|d| rongyuan::read(&*d)) {
                Ok(Some(status)) => {
                    print_reading("Rongyuan keyboard", status.keyboard);
                    print_reading("Rongyuan mouse", status.mouse);
                }
                Ok(None) => println!("{}: no answer", info.product),
                Err(error) => println!("{}: {error:#}", info.product),
            }
        }
    }
    Ok(())
}

fn print_reading(name: &str, reading: BatteryReading) {
    let level = reading.percent.map_or("--".into(), |p| format!("{p}%"));
    let charging = if reading.charging == Some(true) { ", charging" } else { "" };
    println!("{name}: {level} ({:?}{charging})", reading.outcome);
}

fn agent(request: &Request) -> Result<()> {
    match hub_ipc::call(request)? {
        Response::Status { agent_version, pid } => println!("agent {agent_version}, pid {pid}"),
        Response::Devices(devices) => {
            for d in devices {
                println!("{:04X}:{:04X} {}", d.vid, d.pid, d.name);
            }
        }
        Response::Ok => println!("ok"),
        Response::Error(error) => bail!(error),
    }
    Ok(())
}
