use anyhow::{Context, Result, bail};
use hub_core::{
    AlertRule, BatteryReading, CurvePoint, DeviceState, Direction, Effect, FanMode, FanState,
    HelperState, Lighting, Place, Rgb, Snapshot,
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
  fans       fans and temperatures inside the computer
  fan <id> auto               leave a fan to the computer
  fan <id> <percent>          always the same speed
  fan <id> <sensor> <celsius>:<percent> <celsius>:<percent> [...]
             by a temperature, with 2 to 8 points
  update     what is known about new versions of the app
  update look|install         look for one now, or install the one that was found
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
        ["fans"] => fans(),
        ["fan", id, ref mode @ ..] if !mode.is_empty() => {
            agent(&Request::SetFan { id: id.into(), mode: fan_mode(mode)? })
        }
        ["update"] => {
            println!("{:#?}", snapshot()?.update);
            Ok(())
        }
        ["update", "look"] => agent(&Request::LookForUpdate),
        ["update", "install"] => agent(&Request::InstallUpdate),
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

fn fan_mode(words: &[&str]) -> Result<FanMode> {
    let mode = match words {
        ["auto"] => FanMode::Auto,
        [percent] => FanMode::Fixed(percent.trim_end_matches('%').parse()?),
        [sensor, points @ ..] => {
            let point = |text: &&str| {
                let (celsius, percent) = text.split_once(':').context("a point is like 60:50")?;
                Ok(CurvePoint { celsius: celsius.parse()?, percent: percent.parse()? })
            };
            let points = points.iter().map(point).collect::<Result<_>>()?;
            FanMode::Curve { sensor: (*sensor).into(), points }
        }
        [] => bail!("{USAGE}"),
    };
    mode.check().map_err(anyhow::Error::msg)?;
    Ok(mode)
}

fn fans() -> Result<()> {
    let (helper, report, rules) = match hub_ipc::call(&Request::Fans)? {
        Response::Fans { helper, report, rules } => (helper, report, rules),
        Response::Error(error) => bail!(error),
        other => bail!("unexpected answer: {other:?}"),
    };
    if !matches!(helper, HelperState::On { .. }) {
        println!("helper: {helper:?}");
    }
    for sensor in report.sensors {
        let celsius = sensor.celsius.map_or("--".into(), |c| format!("{c} °C"));
        println!("{:<12} {:<32} {celsius:>7}", sensor.id, sensor.name);
    }
    for fan in report.fans {
        let rpm = fan.rpm.map_or("--".into(), |rpm| format!("{rpm} rpm"));
        let percent = fan.percent.map_or("--".into(), |p| format!("{p}%"));
        let state = match fan.state {
            FanState::ReadOnly => "read only".into(),
            FanState::Auto => "left to the computer".into(),
            FanState::Controlled => "controlled".into(),
            FanState::TooHot => "full speed, too hot".into(),
            FanState::Fault(fault) => format!("back to the computer: {fault:?}"),
        };
        println!("{:<12} {:<32} {rpm:>9} {percent:>5}  {state}", fan.id, fan.name);
        match rules.iter().find(|r| r.id == fan.id).map(|r| &r.mode) {
            None | Some(FanMode::Auto) => {}
            Some(FanMode::Fixed(percent)) => println!("  chosen: {percent}%"),
            Some(FanMode::Curve { sensor, points }) => {
                let points = points.iter().map(|p| format!("{}:{}", p.celsius, p.percent));
                println!("  chosen: {sensor} {}", points.collect::<Vec<_>>().join(" "));
            }
        }
    }
    report.notes.iter().for_each(|note| println!("note: {note}"));
    Ok(())
}

fn snapshot() -> Result<Snapshot> {
    match hub_ipc::call(&Request::Snapshot { after: None })? {
        Response::Snapshot { snapshot, .. } => Ok(*snapshot),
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
        // Only the window asks for it.
        Response::Computer(_) => {}
        // Has its own command.
        Response::Fans { .. } => {}
        Response::Ok => println!("ok"),
        Response::Error(error) => bail!(error),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_choices_for_a_fan() {
        assert_eq!(fan_mode(&["auto"]).unwrap(), FanMode::Auto);
        assert_eq!(fan_mode(&["45%"]).unwrap(), FanMode::Fixed(45));
        let points =
            [(40, 30), (80, 100)].map(|(celsius, percent)| CurvePoint { celsius, percent });
        let curve = FanMode::Curve { sensor: "cpu".into(), points: points.into() };
        assert_eq!(fan_mode(&["cpu", "40:30", "80:100"]).unwrap(), curve);
        for wrong in [&["101"][..], &["fast"], &["cpu", "40:30"], &["cpu", "60:50", "40:60"]] {
            assert!(fan_mode(wrong).is_err(), "{wrong:?}");
        }
    }
}
