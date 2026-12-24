//! Changes one fan for a few seconds and gives it back, to check a board before it is added to
//! `BOARDS` for good. Needs an administrator. `try_fan <fan> <percent> <file>`

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use std::fs::File;
    use std::io::Write;
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use anyhow::{Context, ensure};
    use hub_core::{FanMode, FanRule, FanState};

    let args: Vec<_> = std::env::args().skip(1).collect();
    let [id, percent, path] = &args[..] else { anyhow::bail!("try_fan <fan> <percent> <file>") };
    let mut out = File::create(path)?;
    let mut fans = hub_fans::open();
    let mut show = |fans: &mut hub_fans::control::Controller, step: &str| -> anyhow::Result<_> {
        let report = fans.report();
        let cpu = report.sensors.iter().find(|s| s.id == hub_fans::CPU).and_then(|s| s.celsius);
        let fan = report.fans.into_iter().find(|f| f.id == *id).context("there is no such fan")?;
        writeln!(out, "{step} {:?} rpm {:?}% {:?}, cpu {cpu:?}", fan.rpm, fan.percent, fan.state)?;
        Ok(fan)
    };
    let before = show(&mut fans, "before")?;
    ensure!(before.state == FanState::Auto && before.rpm > Some(0), "this fan cannot be tried");
    let rules = [FanRule { id: id.clone(), mode: FanMode::Fixed(percent.parse()?) }];
    // Whatever goes wrong from here on, `fans` gives the fan back when it is dropped.
    for _ in 0..6 {
        fans.control(&rules, Instant::now()).map_err(anyhow::Error::msg)?;
        sleep(Duration::from_secs(2));
        show(&mut fans, "during")?;
    }
    let back = fans.release_all();
    for _ in 0..4 {
        sleep(Duration::from_secs(2));
        show(&mut fans, "after ")?;
    }
    writeln!(out, "given back: {back}")?;
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Only on Windows so far.");
}
