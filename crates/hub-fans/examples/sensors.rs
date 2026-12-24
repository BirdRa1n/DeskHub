//! Prints fans and temperatures every second, and changes none. Needs an administrator for the
//! motherboard and the processor. `sensors [seconds] [file]`

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use std::io::Write;
    use std::time::Duration;

    let mut args = std::env::args().skip(1);
    let seconds = args.next().map_or(Ok(5), |text| text.parse())?;
    let mut out: Box<dyn Write> = match args.next() {
        Some(path) => Box::new(std::fs::File::create(path)?),
        None => Box::new(std::io::stdout()),
    };
    let mut fans = hub_fans::open();
    for second in 0..seconds {
        let report = fans.report();
        if second == 0 {
            report.notes.iter().try_for_each(|note| writeln!(out, "{note}"))?;
        }
        writeln!(out, "-- {second}")?;
        for sensor in report.sensors {
            writeln!(out, "{:<28} {:?} C", sensor.id, sensor.celsius)?;
        }
        for fan in report.fans {
            writeln!(out, "{:<28} {:?} rpm {:?}% {:?}", fan.id, fan.rpm, fan.percent, fan.state)?;
        }
        out.flush()?;
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Only on Windows so far.");
}
