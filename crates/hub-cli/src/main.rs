use anyhow::{Context, Result, bail};
use hub_core::{
    AlertRule, BatteryReading, DeviceState, Direction, Effect, Lighting, Place, Rgb, Snapshot,
};
use hub_drivers::driver_for;
use hub_ipc::{Request, Response};
use hub_transport::{HidApiTransport, HidTransport};

const USAGE: &str = "usage: hub-cli <command>
  list       every HID device, read directly
  battery    battery of the supported devices, read directly
  status     version and process id of the running agent
  devices    devices and levels as known by the running agent
  watch      like devices, again after every change
  refresh    make the running agent read everything again
  history <id>          battery history of a device, times in unix seconds
  alert <id> <percent>  change when a device alerts
  lights     lights of each device, their effects and state
  light <id> <effect> [RRGGBB] [brightness %] [speed %] [right|left|down|up]
             change the lights; the effect none leaves them alone
  borrow <vendor:product> on|off
             let the controllers of OpenRGB light a device that has none here, untested
  desk       places of the devices, the effect for all of them and the profiles
  desk light <effect> [...]   one effect for all devices, with the same settings;
             none gives each device its own lights back
  desk place <id> <x> <y>     move a device, on a desk of 1000 by 440
  profile save|apply|delete <name>
  open       open the window
  shutdown   stop the running agent";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["list"] => list(),
        ["battery"] => battery(),
        ["status"] => agent(&Request::Status),
        ["devices"] => agent(&Request::Snapshot { after: None }),
        ["watch"] => watch(),
        ["refresh"] => agent(&Request::Refresh),
        ["history", id] => agent(&Request::History { id: id.into() }),
        ["alert", id, percent] => {
            let rule = AlertRule { percent: percent.parse()?, ..Default::default() };
            agent(&Request::SetAlert { id: id.into(), rule })
        }
        ["lights"] => lights(),
        ["light", id, ref settings @ ..] if !settings.is_empty() => {
            agent(&Request::SetLighting { id: id.into(), lighting: lighting(settings)? })
        }
        ["borrow", product, on @ ("on" | "off")] => {
            agent(&Request::SetBorrowed { products: vec![product.into()], on: on == "on" })
        }
        ["desk"] => desk(),
        ["desk", "light", ref settings @ ..] if !settings.is_empty() => {
            agent(&Request::SetShared { lighting: lighting(settings)? })
        }
        ["desk", "place", id, x, y] => {
            let place = Place { x: x.parse()?, y: y.parse()? };
            agent(&Request::SetPlace { id: id.into(), place })
        }
        ["profile", "save", name] => agent(&Request::SaveProfile { name: name.into() }),
        ["profile", "apply", name] => agent(&Request::ApplyProfile { name: name.into() }),
        ["profile", "delete", name] => agent(&Request::DeleteProfile { name: name.into() }),
        ["open"] => agent(&Request::OpenWindow),
        ["shutdown"] => agent(&Request::Shutdown),
        _ => bail!("{USAGE}"),
    }
}

fn lower(value: impl std::fmt::Debug) -> String {
    format!("{value:?}").to_lowercase()
}

fn lighting(settings: &[&str]) -> Result<Option<Lighting>> {
    if settings == ["none"] {
        return Ok(None);
    }
    let mut lighting = Lighting::default();
    let mut settings = settings.iter();
    if let Some(name) = settings.next() {
        let effect = Effect::ALL.into_iter().find(|e| lower(e) == *name);
        lighting.effect = effect.with_context(|| {
            format!("no effect {name}, only {}", Effect::ALL.map(lower).join(", "))
        })?;
    }
    if let Some(color) = settings.next() {
        lighting.color = Rgb::parse(color).context("the color must be like FF8800")?;
    }
    for value in [&mut lighting.brightness, &mut lighting.speed] {
        if let Some(percent) = settings.next() {
            *value = percent.parse()?;
        }
    }
    if let Some(name) = settings.next() {
        let direction = Direction::ALL.into_iter().find(|d| lower(d) == *name);
        lighting.direction = direction.with_context(|| format!("no direction {name}"))?;
    }
    if lighting.brightness > 100 || lighting.speed > 100 || settings.next().is_some() {
        bail!("{USAGE}");
    }
    Ok(Some(lighting))
}

fn snapshot() -> Result<Snapshot> {
    match hub_ipc::call(&Request::Snapshot { after: None })? {
        Response::Snapshot { snapshot, .. } => Ok(snapshot),
        other => bail!("unexpected answer: {other:?}"),
    }
}

fn describe(l: Lighting) -> String {
    let (effect, direction) = (lower(l.effect), lower(l.direction));
    let color = l.color.hex();
    format!("{effect} #{color} brightness {}% speed {}% {direction}", l.brightness, l.speed)
}

fn desk() -> Result<()> {
    let snapshot = snapshot()?;
    let desk = &snapshot.desk;
    println!("all devices: {}", desk.shared.map_or("off".into(), describe));
    for (device, place) in desk.arrange(&snapshot.devices) {
        println!("  {}  {}  at {} {}", device.id, device.name, place.x, place.y);
    }
    for profile in &desk.profiles {
        let used = if desk.uses(profile, &snapshot.devices) { ", in use" } else { "" };
        println!("profile: {}{used}", profile.name);
    }
    Ok(())
}

fn lights() -> Result<()> {
    for device in snapshot()?.devices {
        if let Some(borrowed) = &device.borrowed {
            println!(
                "{}  {}  OpenRGB: {:?}",
                borrowed.products.join(" "),
                device.name,
                borrowed.state
            );
        }
        let Some(lights) = device.lights else { continue };
        println!("{}  {}  {:?}", device.id, device.name, lights.status);
        let effects: Vec<_> = lights.effects.iter().map(|s| lower(s.effect)).collect();
        println!("  effects: {}", effects.join(", "));
        for zone in lights.zones {
            println!("  zone: {}, {} LEDs", zone.name, zone.leds);
        }
        if let Some(l) = lights.lighting {
            println!("  now: {}", describe(l));
        }
    }
    Ok(())
}

fn list() -> Result<()> {
    let mut transport = HidApiTransport::new()?;
    let mut infos = transport.enumerate()?;
    infos.sort_by_key(|i| (i.vid, i.pid, i.interface));
    for group in infos.chunk_by(|a, b| (a.vid, a.pid) == (b.vid, b.pid)) {
        println!("{:04X}:{:04X} {}", group[0].vid, group[0].pid, group[0].product);
        for info in group {
            println!(
                "  interface {:2}  usage {:04X}:{:04X}  in/out/feature {}/{}/{}  {:?}",
                info.interface,
                info.usage_page,
                info.usage,
                info.sizes.input,
                info.sizes.output,
                info.sizes.feature,
                info.bus
            );
        }
    }
    for (vid, pid) in transport.blocked(&infos) {
        println!("{vid:04X}:{pid:04X} in use by another program");
    }
    Ok(())
}

fn battery() -> Result<()> {
    let mut transport = HidApiTransport::new()?;
    let infos = transport.enumerate()?;
    for info in &infos {
        let Some(driver) = driver_for(info, &infos) else { continue };
        // One device failing must not hide the others.
        match driver.poll(&transport, info, &infos) {
            Ok(found) => {
                for f in found {
                    print_reading(f.name.as_deref().unwrap_or(&f.slot), f.reading);
                }
            }
            Err(error) => println!("{}: {error:#}", info.product),
        }
    }
    Ok(())
}

fn print_reading(name: &str, reading: BatteryReading) {
    let level = reading.percent.map_or("--".into(), |p| format!("{p}%"));
    let charging = if reading.charging == Some(true) { ", charging" } else { "" };
    println!("{name}: {level} ({:?}{charging})", reading.outcome);
}

fn print_device(d: &DeviceState) {
    let level = d.level.map_or("--".into(), |l| format!("{}%", l.percent));
    let charging = if d.is_charging() { ", charging" } else { "" };
    println!("{:<20} {:<32} {level:>4}  {:?}{charging}", d.id, d.name, d.status);
}

fn watch() -> Result<()> {
    let mut after = None;
    loop {
        match hub_ipc::call(&Request::Snapshot { after })? {
            Response::Snapshot { revision, .. } if after == Some(revision) => {}
            Response::Snapshot { revision, snapshot } => {
                println!("-- revision {revision}, scanning: {}", snapshot.scanning);
                snapshot.devices.iter().for_each(print_device);
                after = Some(revision);
            }
            other => bail!("unexpected answer: {other:?}"),
        }
    }
}

fn agent(request: &Request) -> Result<()> {
    match hub_ipc::call(request)? {
        Response::Status { agent_version, pid } => println!("agent {agent_version}, pid {pid}"),
        Response::Snapshot { snapshot, .. } => {
            if let Some(error) = snapshot.error {
                bail!(error);
            }
            snapshot.devices.iter().for_each(print_device);
            if !snapshot.unknown.is_empty() {
                println!("unknown:");
                snapshot.unknown.iter().for_each(print_device);
            }
        }
        Response::Startup(on) => println!("start with the session: {on:?}"),
        Response::History(samples) => {
            for s in samples {
                println!("{} {}%{}", s.at, s.percent, if s.charging { " charging" } else { "" });
            }
        }
        Response::Ok => println!("ok"),
        Response::Error(error) => bail!(error),
    }
    Ok(())
}
